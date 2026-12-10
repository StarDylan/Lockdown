//! The Home Assistant side of the hub (homeassistant.md): the one WebSocket
//! the integration keeps open, the deliveries sent over it, presence from
//! the entities it reports, and the snapshot the entities are built from.

mod act;
mod follow;
mod proto;
mod send;
mod ws;

pub use follow::follow;
pub use proto::Out;
pub use ws::router;

use crate::db;
use anyhow::Result;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// Why a call through HA didn't happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    NotConnected,
    Failed(String),
}

type Reply = oneshot::Sender<Result<(), String>>;

#[derive(Default)]
struct Inner {
    /// The live connection: its number and the way to send to it.
    conn: Option<(u64, mpsc::UnboundedSender<Out>)>,
    next: u64,
    pending: HashMap<u64, Reply>,
    /// The latest state of each watched entity.
    states: HashMap<String, String>,
}

pub struct HaHub {
    db: SqlitePool,
    inner: Mutex<Inner>,
    /// How long a delivery waits for HA's answer.
    pub call_timeout: Duration,
}

impl HaHub {
    pub fn new(db: SqlitePool) -> Self {
        HaHub {
            db,
            inner: Mutex::default(),
            call_timeout: Duration::from_secs(15),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_connected(&self) -> bool {
        self.lock().conn.is_some()
    }

    /// A new connection replaces any earlier one, whose sender is dropped
    /// so its socket closes. Returns its number and what to send on it.
    pub fn attach(&self) -> (u64, mpsc::UnboundedReceiver<Out>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut g = self.lock();
        g.next += 1;
        let id = g.next;
        g.conn = Some((id, tx));
        g.states.clear();
        (id, rx)
    }

    /// The connection closed. Calls waiting on it fail.
    pub fn detach(&self, id: u64) {
        let mut g = self.lock();
        if g.conn.as_ref().is_some_and(|(c, _)| *c == id) {
            g.conn = None;
            g.states.clear();
            for (_, reply) in g.pending.drain() {
                let _ = reply.send(Err("Home Assistant disconnected".into()));
            }
        }
    }

    /// Drops the connection, e.g. after the hub page disconnects HA.
    pub fn drop_connection(&self) {
        let id = self.lock().conn.as_ref().map(|(c, _)| *c);
        if let Some(id) = id {
            self.detach(id);
        }
    }

    /// Sends if connected.
    pub fn send(&self, out: Out) -> bool {
        match &self.lock().conn {
            Some((_, tx)) => tx.send(out).is_ok(),
            None => false,
        }
    }

    /// Calls an HA service and waits for its result.
    pub async fn call(&self, service: &str, data: serde_json::Value) -> Result<(), CallError> {
        let (reply, rx) = oneshot::channel();
        {
            let mut g = self.lock();
            let Some((_, tx)) = g.conn.clone() else {
                return Err(CallError::NotConnected);
            };
            g.next += 1;
            let id = g.next;
            g.pending.insert(id, reply);
            let out = Out::Call {
                id,
                service: service.into(),
                data,
            };
            if tx.send(out).is_err() {
                g.pending.remove(&id);
                return Err(CallError::NotConnected);
            }
        }
        match tokio::time::timeout(self.call_timeout, rx).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(e))) => Err(CallError::Failed(e)),
            Ok(Err(_)) => Err(CallError::Failed("Home Assistant disconnected".into())),
            Err(_) => Err(CallError::Failed(format!(
                "Home Assistant didn't answer within {} seconds",
                self.call_timeout.as_secs()
            ))),
        }
    }

    fn finish_call(&self, id: u64, result: Result<(), String>) {
        if let Some(reply) = self.lock().pending.remove(&id) {
            let _ = reply.send(result);
        }
    }

    /// The last state HA reported for an entity.
    pub fn state(&self, entity: &str) -> Option<String> {
        self.lock().states.get(entity).cloned()
    }

    fn set_states(&self, states: HashMap<String, String>) {
        self.lock().states.extend(states);
    }

    /// Tells HA which entities presence needs. Call after the sources change.
    pub async fn refresh_watch(&self) -> Result<()> {
        if !self.is_connected() {
            return Ok(());
        }
        let mut entities: Vec<String> = db::presence_sources(&self.db, None)
            .await?
            .into_iter()
            .map(|p| p.entity_id)
            .collect();
        entities.sort();
        entities.dedup();
        self.send(Out::Watch { entities });
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests;
