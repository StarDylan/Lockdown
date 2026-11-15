//! MQTT (P7): Home Assistant discovery entities, the retained
//! `lockdown/state` the light automations read, and the hub's last-will.

use crate::engine::{Actor, Engine, Summary};
use anyhow::{Context, Result};
use lockdown_protocol::Level;
use rumqttc::{AsyncClient, Event, LastWill, MqttOptions, Packet, QoS};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub const STATE_TOPIC: &str = "lockdown/state";
pub const STATUS_TOPIC: &str = "lockdown/status";
pub const DRILL_SET_TOPIC: &str = "lockdown/drill_mode/set";
pub const DRILL_STATE_TOPIC: &str = "lockdown/drill_mode";

pub(crate) mod alarms;
mod computers;
mod discovery;
pub use discovery::discovery;

pub struct MqttConfig {
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

fn options(cfg: &MqttConfig) -> Result<MqttOptions> {
    let u = url::Url::parse(&cfg.url).context("MQTT_URL is not a URL")?;
    let host = u.host_str().context("MQTT_URL has no host")?.to_string();
    let port = u.port().unwrap_or(1883);
    let mut o = MqttOptions::new("lockdown-hub", host, port);
    o.set_keep_alive(Duration::from_secs(30));
    // The broker keeps the hub's subscriptions and holds alarms published
    // while the hub was away (D62), instead of dropping them.
    o.set_clean_session(false);
    o.set_last_will(LastWill::new(
        STATUS_TOPIC,
        "offline",
        QoS::AtLeastOnce,
        true,
    ));
    let user = cfg
        .username
        .clone()
        .or_else(|| (!u.username().is_empty()).then(|| u.username().to_string()));
    let pass = cfg
        .password
        .clone()
        .or_else(|| u.password().map(str::to_string));
    if let Some(user) = user {
        o.set_credentials(user, pass.unwrap_or_default());
    }
    Ok(o)
}

pub fn state_payload(s: &Summary) -> Value {
    let name = Level::from_number(s.level)
        .filter(|_| s.active_count > 0)
        .map(|l| l.label())
        .unwrap_or("none");
    json!({
        "level": s.level,
        "level_name": name,
        "unacked_level": s.unacked_level,
        "active_count": s.active_count,
        "drill": s.drill,
        "alarms": s.alarms,
    })
}

async fn publish_state(client: &AsyncClient, engine: &Engine) -> Result<()> {
    let s = engine.summary().await?;
    client
        .publish(
            STATE_TOPIC,
            QoS::AtLeastOnce,
            true,
            state_payload(&s).to_string(),
        )
        .await?;
    client
        .publish(
            DRILL_STATE_TOPIC,
            QoS::AtLeastOnce,
            true,
            if s.drill { "ON" } else { "OFF" },
        )
        .await?;
    Ok(())
}

/// Turning the drill switch on starts a P-high drill; off clears every drill.
async fn drill_command(engine: &Engine, payload: &str) -> Result<()> {
    let by = Actor {
        via: Some("Home Assistant".into()),
        ..Actor::default()
    };
    if payload.eq_ignore_ascii_case("ON") {
        if !engine.summary().await?.drill {
            engine.drill(Level::High, None, &by).await?;
        }
    } else {
        for a in crate::db::active_alarms(&engine.db).await? {
            if a.is_drill {
                engine
                    .act(
                        a.id,
                        crate::engine::Action::AllClear {
                            reason: crate::engine::ClearReason::PlannedWork,
                        },
                        &by,
                    )
                    .await?;
            }
        }
    }
    Ok(())
}

pub async fn run(
    cfg: MqttConfig,
    engine: Arc<Engine>,
    connected: Arc<std::sync::atomic::AtomicBool>,
) -> Result<()> {
    let (client, mut events) = AsyncClient::new(options(&cfg)?, 64);

    // Publish whenever alarm state changes.
    {
        let client = client.clone();
        let engine = engine.clone();
        let mut changed = engine.changed.subscribe();
        tokio::spawn(async move {
            loop {
                if changed.changed().await.is_err() {
                    return;
                }
                if let Err(e) = publish_state(&client, &engine).await {
                    tracing::debug!("mqtt publish: {e:#}");
                }
            }
        });
    }

    tokio::spawn(computers::run(client.clone(), engine.clone()));

    // Alarms raised over MQTT (D62) are handled one at a time, in the
    // order they came, so a raise is never overtaken by its resolve.
    let (alarm_tx, mut alarm_rx) = tokio::sync::mpsc::unbounded_channel::<(String, Vec<u8>)>();
    {
        let client = client.clone();
        let engine = engine.clone();
        tokio::spawn(async move {
            while let Some((topic, payload)) = alarm_rx.recv().await {
                if let Err(error) = alarms::handle(&engine, &topic, &payload).await {
                    tracing::warn!(topic, "alarm over MQTT refused: {error}");
                    let report = json!({
                        "error": error,
                        "topic": topic,
                        "payload": String::from_utf8_lossy(&payload),
                    });
                    let _ = client
                        .publish(
                            alarms::ERROR_TOPIC,
                            QoS::AtMostOnce,
                            false,
                            report.to_string(),
                        )
                        .await;
                }
            }
        });
    }

    loop {
        match events.poll().await {
            Ok(Event::Incoming(Packet::ConnAck(_))) => {
                connected.store(true, std::sync::atomic::Ordering::SeqCst);
                tracing::info!("connected to MQTT");
                for (topic, cfg) in discovery() {
                    client
                        .publish(topic, QoS::AtLeastOnce, true, cfg.to_string())
                        .await?;
                }
                client
                    .publish(STATUS_TOPIC, QoS::AtLeastOnce, true, "online")
                    .await?;
                client.subscribe(DRILL_SET_TOPIC, QoS::AtLeastOnce).await?;
                for topic in [alarms::RAISE_TOPIC, alarms::RESOLVE_TOPIC] {
                    client.subscribe(topic, QoS::AtLeastOnce).await?;
                }
                if let Err(e) = publish_state(&client, &engine).await {
                    tracing::warn!("mqtt publish: {e:#}");
                }
                engine.agents.changed.send_modify(|v| *v += 1);
            }
            Ok(Event::Incoming(Packet::Publish(p))) if p.topic == DRILL_SET_TOPIC => {
                let payload = String::from_utf8_lossy(&p.payload).to_string();
                let engine = engine.clone();
                tokio::spawn(async move {
                    if let Err(e) = drill_command(&engine, &payload).await {
                        tracing::warn!("drill switch: {e:#}");
                    }
                });
            }
            // A retained message would raise its alarm again at every
            // reconnect, so only live ones count.
            Ok(Event::Incoming(Packet::Publish(p)))
                if alarms::is_alarm_topic(&p.topic) && !p.retain =>
            {
                let _ = alarm_tx.send((p.topic.clone(), p.payload.to_vec()));
            }
            Ok(_) => {}
            Err(e) => {
                connected.store(false, std::sync::atomic::Ordering::SeqCst);
                tracing::warn!("MQTT connection: {e}");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests;
