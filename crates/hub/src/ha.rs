//! Home Assistant over its WebSocket API (P7): presence, Focus and
//! calendars in; iPhone pushes out; notification-action events in.

use crate::db::{self, PersonRow};
use crate::engine::{Action, Actor, Engine};
use crate::notify::{
    ack_action, ack_note_action, parse_action, tag_for, Notifier, PushKind, PushMessage,
};
use crate::presence::Field;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use lockdown_protocol::{AgentAlarm, Level};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

/// Sends service calls to Home Assistant through the connection task.
pub struct HaNotifier {
    tx: mpsc::Sender<Value>,
    connected: Arc<AtomicBool>,
}

pub struct HaConnection {
    rx: mpsc::Receiver<Value>,
    connected: Arc<AtomicBool>,
    ws_url: String,
    token: String,
}

pub fn ha_websocket_url(base: &str) -> Result<String> {
    let mut u = url::Url::parse(base).context("HA_URL is not a URL")?;
    let scheme = match u.scheme() {
        "http" | "ws" => "ws",
        "https" | "wss" => "wss",
        s => bail!("HA_URL has an unsupported scheme {s}"),
    };
    u.set_scheme(scheme).map_err(|_| anyhow!("bad HA_URL"))?;
    u.set_path("/api/websocket");
    Ok(u.to_string())
}

pub fn channel(base_url: &str, token: &str) -> Result<(HaNotifier, HaConnection)> {
    let (tx, rx) = mpsc::channel(256);
    let connected = Arc::new(AtomicBool::new(false));
    Ok((
        HaNotifier {
            tx,
            connected: connected.clone(),
        },
        HaConnection {
            rx,
            connected,
            ws_url: ha_websocket_url(base_url)?,
            token: token.to_string(),
        },
    ))
}

/// The `notify.mobile_app_*` service data for a push.
pub fn push_service_data(msg: &PushMessage) -> Value {
    let mut push = json!({});
    let interruption = match (&msg.kind, msg.level) {
        (PushKind::AllClear, _) => "passive",
        (_, Level::Info | Level::Notice) => "passive",
        (_, Level::Warning) => "time-sensitive",
        // Critical alerts sound through silent mode and Focus (D8).
        (_, Level::Critical | Level::Emergency) => "critical",
    };
    push["interruption-level"] = json!(interruption);
    if interruption == "critical" {
        push["sound"] = json!({ "name": "default", "critical": 1, "volume": 1.0 });
    }
    let mut data = json!({
        "tag": msg.tag(),
        "group": "lockdown",
        "url": msg.url,
        "push": push,
    });
    if msg.kind != PushKind::AllClear {
        data["actions"] = json!([
            { "action": ack_action(msg.alarm_id, &msg.person_id), "title": "Acknowledge" },
            {
                "action": ack_note_action(msg.alarm_id, &msg.person_id),
                "title": "Ack with note",
                "behavior": "textInput",
                "textInputButtonTitle": "Acknowledge",
                "textInputPlaceholder": "What's happening?",
            },
            { "action": "URI", "title": "Open", "uri": msg.url },
        ]);
    }
    json!({ "title": msg.title, "message": msg.message, "data": data })
}

impl HaNotifier {
    async fn call(&self, domain: &str, service: &str, data: Value) -> Result<()> {
        if !self.connected.load(Ordering::SeqCst) {
            bail!("Home Assistant is not connected");
        }
        self.tx
            .send(json!({
                "type": "call_service",
                "domain": domain,
                "service": service,
                "service_data": data,
            }))
            .await
            .map_err(|_| anyhow!("Home Assistant connection task stopped"))
    }
}

#[async_trait]
impl Notifier for HaNotifier {
    async fn push(&self, msg: &PushMessage) -> Result<()> {
        self.call("notify", &msg.notify_service, push_service_data(msg))
            .await
    }

    async fn clear_push(&self, notify_service: &str, alarm_id: i64) -> Result<()> {
        self.call(
            "notify",
            notify_service,
            json!({ "message": "clear_notification", "data": { "tag": tag_for(alarm_id) } }),
        )
        .await
    }

    async fn desktop_alert(&self, device_id: &str, _alarm: &AgentAlarm) -> Result<()> {
        bail!("desktop agent {device_id} isn't connected (agents arrive in Phase 3)")
    }
}

fn state_bool(state: &str, on: &str) -> Option<bool> {
    match state {
        "unknown" | "unavailable" | "" => None,
        s => Some(s == on),
    }
}

/// Which HA entities feed which person's presence.
fn watched(people: &[PersonRow]) -> HashMap<String, (String, Field, &'static str)> {
    let mut m = HashMap::new();
    for p in people {
        if let Some(e) = &p.ha_person_entity {
            m.insert(e.clone(), (p.id.clone(), Field::Home, "home"));
        }
        // The Focus sensor is on while a Focus (e.g. Sleep) is active.
        if let Some(e) = &p.ha_awake_entity {
            m.insert(e.clone(), (p.id.clone(), Field::Awake, "off"));
        }
        if let Some(e) = &p.ha_calendar_entity {
            m.insert(e.clone(), (p.id.clone(), Field::InMeeting, "on"));
        }
    }
    m
}

/// Creates a hub person for each HA person the hub doesn't know yet.
async fn import_people(engine: &Engine, states: &[Value], admins: &[String]) -> Result<()> {
    let known = db::people(&engine.db).await?;
    for s in states {
        let Some(entity) = s["entity_id"].as_str() else {
            continue;
        };
        let Some(id) = entity.strip_prefix("person.") else {
            continue;
        };
        if known
            .iter()
            .any(|p| p.id == id || p.ha_person_entity.as_deref() == Some(entity))
        {
            continue;
        }
        let attrs = &s["attributes"];
        let device = attrs["device_trackers"]
            .as_array()
            .and_then(|d| d.iter().filter_map(Value::as_str).next())
            .and_then(|t| t.strip_prefix("device_tracker."))
            .map(str::to_string);
        let is_admin = attrs["user_id"]
            .as_str()
            .is_some_and(|u| admins.iter().any(|a| a == u));
        let p = PersonRow {
            id: id.to_string(),
            name: attrs["friendly_name"].as_str().unwrap_or(id).to_string(),
            ha_person_entity: Some(entity.to_string()),
            ha_notify_service: device.as_ref().map(|d| format!("mobile_app_{d}")),
            ha_awake_entity: device.as_ref().map(|d| format!("binary_sensor.{d}_focus")),
            ha_calendar_entity: None,
            roles: if is_admin { "admin,member" } else { "member" }.into(),
        };
        tracing::info!(person = %p.id, notify = ?p.ha_notify_service, admin = is_admin, "imported person from Home Assistant");
        let now = engine.clock.now();
        db::upsert_person(&engine.db, &p, now).await?;
        db::audit(
            &engine.db,
            now,
            None,
            "person",
            &p.id,
            &json!({ "imported_from": entity }),
        )
        .await?;
    }
    Ok(())
}

async fn apply_state(engine: &Engine, entity: &str, state: &str) -> Result<()> {
    let people = db::people(&engine.db).await?;
    if let Some((person, field, on)) = watched(&people).get(entity) {
        engine
            .presence_changed(person, *field, state_bool(state, on))
            .await?;
    }
    Ok(())
}

async fn on_action(engine: &Engine, data: &Value) -> Result<()> {
    let Some(parsed) = data["action"].as_str().and_then(parse_action) else {
        return Ok(());
    };
    let note = data["reply_text"]
        .as_str()
        .or_else(|| data["textInput"].as_str())
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty());
    tracing::info!(alarm = parsed.alarm_id, person = %parsed.person_id, "acknowledged from iPhone");
    engine
        .act(
            parsed.alarm_id,
            Action::Ack { note },
            &Actor::person(&parsed.person_id, "iPhone"),
        )
        .await
}

impl HaConnection {
    /// Keeps a connection open forever, reconnecting with growing gaps.
    pub async fn run(mut self, engine: Arc<Engine>) {
        let mut backoff = Duration::from_secs(1);
        loop {
            match self.session(&engine).await {
                Ok(()) => backoff = Duration::from_secs(1),
                Err(e) => tracing::warn!("Home Assistant connection: {e:#}"),
            }
            self.connected.store(false, Ordering::SeqCst);
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(60));
        }
    }

    async fn session(&mut self, engine: &Arc<Engine>) -> Result<()> {
        let (ws, _) = tokio_tungstenite::connect_async(&self.ws_url)
            .await
            .with_context(|| format!("connecting to {}", self.ws_url))?;
        let (mut sink, mut stream) = ws.split();

        // Auth handshake.
        let mut authed = false;
        while let Some(msg) = stream.next().await {
            let Message::Text(t) = msg? else { continue };
            let v: Value = serde_json::from_str(&t)?;
            match v["type"].as_str() {
                Some("auth_required") => {
                    sink.send(Message::Text(
                        json!({ "type": "auth", "access_token": self.token }).to_string(),
                    ))
                    .await?;
                }
                Some("auth_ok") => {
                    authed = true;
                    break;
                }
                Some("auth_invalid") => {
                    bail!("Home Assistant rejected the token: {}", v["message"])
                }
                _ => {}
            }
        }
        if !authed {
            bail!("connection closed during auth");
        }
        tracing::info!("connected to Home Assistant");
        self.connected.store(true, Ordering::SeqCst);

        let mut next_id: u64 = 1;
        let mut pending: HashMap<u64, &'static str> = HashMap::new();
        let mut send =
            |v: Value, purpose: &'static str, pending: &mut HashMap<u64, &'static str>| {
                let mut v = v;
                v["id"] = json!(next_id);
                pending.insert(next_id, purpose);
                next_id += 1;
                Message::Text(v.to_string())
            };
        for (cmd, purpose) in [
            (json!({ "type": "config/auth/list" }), "users"),
            (json!({ "type": "get_states" }), "states"),
            (
                json!({ "type": "subscribe_events", "event_type": "state_changed" }),
                "subscribe",
            ),
            (
                json!({ "type": "subscribe_events", "event_type": "mobile_app_notification_action" }),
                "subscribe",
            ),
        ] {
            sink.send(send(cmd, purpose, &mut pending)).await?;
        }

        let mut admins: Vec<String> = vec![];
        let mut ping = tokio::time::interval(Duration::from_secs(30));
        loop {
            tokio::select! {
                out = self.rx.recv() => {
                    let Some(cmd) = out else { return Ok(()) };
                    sink.send(send(cmd, "call", &mut pending)).await?;
                }
                _ = ping.tick() => {
                    sink.send(send(json!({ "type": "ping" }), "ping", &mut pending)).await?;
                }
                msg = stream.next() => {
                    let Some(msg) = msg else { bail!("Home Assistant closed the connection") };
                    let t = match msg? {
                        Message::Text(t) => t,
                        Message::Close(_) => bail!("Home Assistant closed the connection"),
                        _ => continue,
                    };
                    let v: Value = serde_json::from_str(&t)?;
                    match v["type"].as_str() {
                        Some("result") => {
                            let id = v["id"].as_u64().unwrap_or(0);
                            let purpose = pending.remove(&id).unwrap_or("?");
                            if v["success"] != json!(true) {
                                if purpose != "users" {
                                    tracing::warn!(purpose, "Home Assistant call failed: {}", v["error"]);
                                }
                                continue;
                            }
                            match purpose {
                                "users" => {
                                    admins = v["result"].as_array().into_iter().flatten()
                                        .filter(|u| u["group_ids"].as_array().is_some_and(|g| g.iter().any(|g| g == "system-admin")))
                                        .filter_map(|u| u["id"].as_str().map(str::to_string))
                                        .collect();
                                }
                                "states" => {
                                    let states = v["result"].as_array().cloned().unwrap_or_default();
                                    if let Err(e) = import_people(engine, &states, &admins).await {
                                        tracing::warn!("importing people: {e:#}");
                                    }
                                    for s in &states {
                                        if let (Some(e), Some(st)) = (s["entity_id"].as_str(), s["state"].as_str()) {
                                            apply_state(engine, e, st).await?;
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        Some("pong") => { pending.remove(&v["id"].as_u64().unwrap_or(0)); }
                        Some("event") => {
                            let ev = &v["event"];
                            match ev["event_type"].as_str() {
                                Some("state_changed") => {
                                    let entity = ev["data"]["entity_id"].as_str().unwrap_or_default();
                                    let state = ev["data"]["new_state"]["state"].as_str().unwrap_or("unknown");
                                    apply_state(engine, entity, state).await?;
                                }
                                Some("mobile_app_notification_action") => {
                                    if let Err(e) = on_action(engine, &ev["data"]).await {
                                        tracing::warn!("notification action: {e:#}");
                                    }
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(level: Level, kind: PushKind) -> PushMessage {
        PushMessage {
            notify_service: "mobile_app_sams_iphone".into(),
            person_id: "sam".into(),
            alarm_id: 9,
            level,
            kind,
            title: "Freezer failing".into(),
            message: "Level 3 Critical · 2:14 AM".into(),
            url: "http://hub/alarms/9".into(),
            is_drill: false,
        }
    }

    #[test]
    fn critical_pushes_sound_through_silent_mode() {
        let d = push_service_data(&msg(Level::Critical, PushKind::Alert));
        assert_eq!(d["data"]["push"]["interruption-level"], "critical");
        assert_eq!(d["data"]["push"]["sound"]["critical"], 1);
        assert_eq!(d["data"]["actions"][0]["action"], "LOCKDOWN_ACK:9:sam");
        assert_eq!(d["data"]["actions"][1]["behavior"], "textInput");
        assert_eq!(d["data"]["tag"], "lockdown-9");
    }

    #[test]
    fn interruption_levels_by_level() {
        let il = |l, k| push_service_data(&msg(l, k))["data"]["push"]["interruption-level"].clone();
        assert_eq!(il(Level::Notice, PushKind::Alert), "passive");
        assert_eq!(il(Level::Warning, PushKind::Alert), "time-sensitive");
        assert_eq!(il(Level::Emergency, PushKind::Repeat), "critical");
        assert_eq!(il(Level::Emergency, PushKind::AllClear), "passive");
        assert!(
            push_service_data(&msg(Level::Warning, PushKind::AllClear))["data"]["actions"]
                .is_null()
        );
    }

    #[test]
    fn websocket_url() {
        assert_eq!(
            ha_websocket_url("http://homeassistant:8123").unwrap(),
            "ws://homeassistant:8123/api/websocket"
        );
        assert_eq!(
            ha_websocket_url("https://ha.example/").unwrap(),
            "wss://ha.example/api/websocket"
        );
    }

    #[test]
    fn unknown_states_are_unknown() {
        assert_eq!(state_bool("home", "home"), Some(true));
        assert_eq!(state_bool("not_home", "home"), Some(false));
        assert_eq!(state_bool("unavailable", "home"), None);
    }
}
