//! Connected desktop agents (Phase 3): what each computer reports (D48)
//! and the channel its WebSocket task reads from.
//!
//! A computer that isn't connected is simply absent, so it counts as not
//! in use and its person's desktop targets fall through to phones (safety
//! rule 3).

use anyhow::{anyhow, Result};
use lockdown_protocol::{AgentPresence, HubMessage};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;
use tokio::sync::{mpsc, watch};

struct Conn {
    id: u64,
    presence: AgentPresence,
    showing: Vec<i64>,
    tx: mpsc::UnboundedSender<HubMessage>,
}

/// What one connected computer says right now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentState {
    pub presence: AgentPresence,
    pub showing: Vec<i64>,
}

pub struct AgentRegistry {
    conns: RwLock<HashMap<String, Conn>>,
    next_id: AtomicU64,
    /// Bumped when a computer connects, disconnects or reports something,
    /// so MQTT can republish its entities.
    pub changed: watch::Sender<u64>,
}

impl Default for AgentRegistry {
    fn default() -> Self {
        AgentRegistry {
            conns: RwLock::default(),
            next_id: AtomicU64::new(1),
            changed: watch::channel(0).0,
        }
    }
}

impl AgentRegistry {
    fn bump(&self) {
        self.changed.send_modify(|v| *v += 1);
    }

    /// Registers a connection, replacing (and so closing) any older one
    /// for the same computer. Returns the connection's id.
    pub fn connect(&self, device: &str, tx: mpsc::UnboundedSender<HubMessage>) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        self.conns.write().unwrap().insert(
            device.to_string(),
            Conn {
                id,
                presence: AgentPresence::default(),
                showing: vec![],
                tx,
            },
        );
        self.bump();
        id
    }

    /// Forgets the connection if it's still the current one. Returns
    /// whether it was.
    pub fn disconnect(&self, device: &str, conn: u64) -> bool {
        let mut map = self.conns.write().unwrap();
        if map.get(device).is_some_and(|c| c.id == conn) {
            map.remove(device);
            drop(map);
            self.bump();
            return true;
        }
        false
    }

    /// Drops a computer's connection (its token was revoked).
    pub fn kick(&self, device: &str) {
        if self.conns.write().unwrap().remove(device).is_some() {
            self.bump();
        }
    }

    pub fn presence(&self, device: &str) -> Option<AgentPresence> {
        self.conns.read().unwrap().get(device).map(|c| c.presence)
    }

    pub fn state(&self, device: &str) -> Option<AgentState> {
        self.conns.read().unwrap().get(device).map(|c| AgentState {
            presence: c.presence,
            showing: c.showing.clone(),
        })
    }

    /// Returns whether the value changed.
    pub fn set_presence(&self, device: &str, presence: AgentPresence) -> bool {
        let mut map = self.conns.write().unwrap();
        let Some(c) = map.get_mut(device) else {
            return false;
        };
        if c.presence == presence {
            return false;
        }
        c.presence = presence;
        drop(map);
        self.bump();
        true
    }

    pub fn set_showing(&self, device: &str, mut ids: Vec<i64>) {
        ids.sort_unstable();
        ids.dedup();
        let mut map = self.conns.write().unwrap();
        if let Some(c) = map.get_mut(device) {
            if c.showing != ids {
                c.showing = ids;
                drop(map);
                self.bump();
            }
        }
    }

    pub fn send(&self, device: &str, msg: HubMessage) -> Result<()> {
        let map = self.conns.read().unwrap();
        let c = map
            .get(device)
            .ok_or_else(|| anyhow!("computer {device} isn't connected"))?;
        c.tx.send(msg)
            .map_err(|_| anyhow!("computer {device} just disconnected"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_connection_replaces_the_older_one() {
        let r = AgentRegistry::default();
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        let first = r.connect("mac", tx1);
        let second = r.connect("mac", tx2);
        assert!(rx1.try_recv().is_err());
        // The old task ending doesn't take the new connection with it.
        assert!(!r.disconnect("mac", first));
        r.send("mac", HubMessage::Ping).unwrap();
        assert_eq!(rx2.try_recv().unwrap(), HubMessage::Ping);
        assert!(r.disconnect("mac", second));
        assert!(r.send("mac", HubMessage::Ping).is_err());
    }

    #[test]
    fn presence_reports_only_changes() {
        let r = AgentRegistry::default();
        let (tx, _rx) = mpsc::unbounded_channel();
        r.connect("pc", tx);
        assert!(!r.set_presence("pc", AgentPresence { in_use: false }));
        assert!(r.set_presence("pc", AgentPresence { in_use: true }));
        assert_eq!(r.presence("pc"), Some(AgentPresence { in_use: true }));
        assert!(!r.set_presence("laptop", AgentPresence { in_use: true }));
    }
}
