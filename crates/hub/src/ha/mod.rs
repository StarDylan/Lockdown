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
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

/// One HA entity as the hub last saw it.
#[derive(Debug, Clone, Serialize)]
pub struct EntityState {
    pub entity_id: String,
    pub state: String,
    pub name: String,
}

/// What the hub knows about Home Assistant right now: every entity's state
/// and the notify services, for the pickers on the People page.
#[derive(Default)]
pub struct HaCache {
    pub configured: AtomicBool,
    pub connected: AtomicBool,
    states: RwLock<BTreeMap<String, EntityState>>,
    notify_services: RwLock<Vec<String>>,
}

impl HaCache {
    pub fn entities(&self) -> Vec<EntityState> {
        self.states.read().unwrap().values().cloned().collect()
    }
    pub fn state(&self, entity: &str) -> Option<EntityState> {
        self.states.read().unwrap().get(entity).cloned()
    }
    pub fn notify_services(&self) -> Vec<String> {
        self.notify_services.read().unwrap().clone()
    }
    fn set(&self, s: &Value) {
        let Some(id) = s["entity_id"].as_str() else {
            return;
        };
        let e = EntityState {
            entity_id: id.to_string(),
            state: s["state"].as_str().unwrap_or("unknown").to_string(),
            name: s["attributes"]["friendly_name"]
                .as_str()
                .unwrap_or(id)
                .to_string(),
        };
        self.states.write().unwrap().insert(id.to_string(), e);
    }
    fn remove(&self, entity: &str) {
        self.states.write().unwrap().remove(entity);
    }
}

/// Sends service calls to Home Assistant through the connection task.
pub struct HaNotifier {
    tx: mpsc::Sender<Value>,
    cache: Arc<HaCache>,
}

pub struct HaConnection {
    rx: mpsc::Receiver<Value>,
    cache: Arc<HaCache>,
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

pub fn channel(base_url: &str, token: &str) -> Result<(HaNotifier, HaConnection, Arc<HaCache>)> {
    let (tx, rx) = mpsc::channel(256);
    let cache = Arc::new(HaCache::default());
    Ok((
        HaNotifier {
            tx,
            cache: cache.clone(),
        },
        HaConnection {
            rx,
            cache: cache.clone(),
            ws_url: ha_websocket_url(base_url)?,
            token: token.to_string(),
        },
        cache,
    ))
}

/// The `notify.mobile_app_*` service data for a push.
pub fn push_service_data(msg: &PushMessage) -> Value {
    let mut push = json!({});
    let interruption = match (&msg.kind, msg.level) {
        (PushKind::AllClear | PushKind::Test, _) => "passive",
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
    if !matches!(msg.kind, PushKind::AllClear | PushKind::Test) {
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
        if !self.cache.connected.load(Ordering::SeqCst) {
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

mod conn;
mod people;
pub use people::refresh_person;

#[cfg(test)]
mod tests;
