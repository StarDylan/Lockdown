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

fn device() -> Value {
    json!({
        "identifiers": ["lockdown_hub"],
        "name": "Lockdown",
        "manufacturer": "Lockdown",
        "model": "lockdown-hub",
        "sw_version": env!("CARGO_PKG_VERSION"),
    })
}

/// `(topic, config)` for each discovery entity.
pub fn discovery() -> Vec<(String, Value)> {
    let avail = json!([{ "topic": STATUS_TOPIC }]);
    vec![
        (
            "homeassistant/sensor/lockdown/level/config".into(),
            json!({
                "name": "Level",
                "object_id": "lockdown_level",
                "unique_id": "lockdown_level",
                "state_topic": STATE_TOPIC,
                "value_template": "{{ value_json.level }}",
                "json_attributes_topic": STATE_TOPIC,
                "icon": "mdi:alarm-light",
                "availability": avail,
                "device": device(),
            }),
        ),
        (
            "homeassistant/sensor/lockdown/active_count/config".into(),
            json!({
                "name": "Active count",
                "object_id": "lockdown_active_count",
                "unique_id": "lockdown_active_count",
                "state_topic": STATE_TOPIC,
                "value_template": "{{ value_json.active_count }}",
                "icon": "mdi:counter",
                "availability": avail,
                "device": device(),
            }),
        ),
        (
            "homeassistant/binary_sensor/lockdown/hub/config".into(),
            json!({
                "name": "Hub",
                "object_id": "lockdown_hub",
                "unique_id": "lockdown_hub",
                "state_topic": STATUS_TOPIC,
                "payload_on": "online",
                "payload_off": "offline",
                "device_class": "connectivity",
                "device": device(),
            }),
        ),
        (
            "homeassistant/switch/lockdown/drill_mode/config".into(),
            json!({
                "name": "Drill mode",
                "object_id": "lockdown_drill_mode",
                "unique_id": "lockdown_drill_mode",
                "state_topic": DRILL_STATE_TOPIC,
                "command_topic": DRILL_SET_TOPIC,
                "payload_on": "ON",
                "payload_off": "OFF",
                "icon": "mdi:test-tube",
                "availability": avail,
                "device": device(),
            }),
        ),
    ]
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

/// Turning the drill switch on starts a Level 3 drill; off clears every drill.
async fn drill_command(engine: &Engine, payload: &str) -> Result<()> {
    let by = Actor {
        via: Some("Home Assistant".into()),
        ..Actor::default()
    };
    if payload.eq_ignore_ascii_case("ON") {
        if !engine.summary().await?.drill {
            engine.drill(Level::Critical, None, &by).await?;
        }
    } else {
        for a in crate::db::active_alarms(&engine.db).await? {
            if a.is_drill {
                engine
                    .act(
                        a.id,
                        crate::engine::Action::AllClear {
                            reason: crate::engine::ClearReason::PlannedWork,
                            details: Some("Drill switched off in Home Assistant".into()),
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
                if let Err(e) = publish_state(&client, &engine).await {
                    tracing::warn!("mqtt publish: {e:#}");
                }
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
mod tests {
    use super::*;

    #[test]
    fn discovery_entities_have_the_documented_ids() {
        let ids: Vec<String> = discovery()
            .iter()
            .map(|(_, c)| c["object_id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            ids,
            [
                "lockdown_level",
                "lockdown_active_count",
                "lockdown_hub",
                "lockdown_drill_mode"
            ]
        );
    }

    #[test]
    fn state_with_nothing_active() {
        let s = Summary {
            level: 0,
            unacked_level: 0,
            active_count: 0,
            drill: false,
            alarms: vec![],
        };
        let p = state_payload(&s);
        assert_eq!(p["level"], 0);
        assert_eq!(p["level_name"], "none");
    }

    #[test]
    fn credentials_from_url_or_settings() {
        let o = options(&MqttConfig {
            url: "mqtt://lockdown:pw@mosquitto:1884".into(),
            username: None,
            password: None,
        })
        .unwrap();
        assert_eq!(o.broker_address(), ("mosquitto".to_string(), 1884));
        assert_eq!(
            o.credentials(),
            Some(("lockdown".to_string(), "pw".to_string()))
        );
    }
}
