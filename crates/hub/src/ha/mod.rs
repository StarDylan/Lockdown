//! Home Assistant over its WebSocket API (P7): presence, Focus and
//! calendars in; iPhone pushes out; notification-action events in.

use crate::db::{self, PersonRow};
use crate::engine::{Action, Actor, Engine};
use crate::notify::{ack_action, parse_action, tag_for, Notifier, PushKind, PushMessage};
use crate::presence::Field;
use anyhow::{anyhow, bail, Context, Result};
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use lockdown_protocol::Level;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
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

/// How long Home Assistant gets to answer a service call. It usually
/// answers within milliseconds; the engine waits, so this stays short.
const CALL_TIMEOUT: Duration = Duration::from_secs(8);

/// A service call, and where to send Home Assistant's answer if anyone
/// is waiting for it.
type Call = (Value, Option<oneshot::Sender<Result<()>>>);

/// Sends service calls to Home Assistant through the connection task.
pub struct HaNotifier {
    tx: mpsc::Sender<Call>,
    cache: Arc<HaCache>,
}

pub struct HaConnection {
    rx: mpsc::Receiver<Call>,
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
        (PushKind::Test, _) => "passive",
        (_, Level::Low) => "passive",
        (_, Level::Medium) => "time-sensitive",
        // Critical alerts sound through silent mode and Focus (D8).
        (_, Level::High | Level::Emergency) => "critical",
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
    if msg.kind != PushKind::Test {
        data["actions"] = json!([
            { "action": ack_action(msg.alarm_id, &msg.person_id), "title": "Ack" },
            { "action": "URI", "title": "Open", "uri": msg.url },
        ]);
    }
    json!({ "title": msg.title, "message": msg.message, "data": data })
}

impl HaNotifier {
    /// Calls a service. With `wait`, the result is Home Assistant's own
    /// answer, so a notify service that doesn't exist is a failure
    /// rather than "sent".
    async fn call(&self, domain: &str, service: &str, data: Value, wait: bool) -> Result<()> {
        if !self.cache.connected.load(Ordering::SeqCst) {
            bail!("Home Assistant is not connected");
        }
        let (reply, answer) = oneshot::channel();
        let cmd = json!({
            "type": "call_service",
            "domain": domain,
            "service": service,
            "service_data": data,
        });
        self.tx
            .send((cmd, wait.then_some(reply)))
            .await
            .map_err(|_| anyhow!("Home Assistant connection task stopped"))?;
        if !wait {
            return Ok(());
        }
        match tokio::time::timeout(CALL_TIMEOUT, answer).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => bail!("Home Assistant disconnected before it answered"),
            Err(_) => bail!(
                "Home Assistant didn't answer within {} s",
                CALL_TIMEOUT.as_secs()
            ),
        }
    }
}

/// What Home Assistant said about a call, in words for the alarm page.
pub(super) fn call_result(v: &Value) -> Result<()> {
    if v["success"] == json!(true) {
        return Ok(());
    }
    let e = &v["error"];
    let msg = e["message"]
        .as_str()
        .or_else(|| e["code"].as_str())
        .unwrap_or("the call failed");
    bail!("Home Assistant said: {msg}")
}

#[async_trait]
impl Notifier for HaNotifier {
    async fn push(&self, msg: &PushMessage) -> Result<()> {
        self.call("notify", &msg.notify_service, push_service_data(msg), true)
            .await
    }

    async fn clear_push(&self, notify_service: &str, alarm_id: i64) -> Result<()> {
        self.call(
            "notify",
            notify_service,
            json!({ "message": "clear_notification", "data": { "tag": tag_for(alarm_id) } }),
            false,
        )
        .await
    }
}

mod conn;
mod people;
pub use people::refresh_person;

#[cfg(test)]
mod tests;
