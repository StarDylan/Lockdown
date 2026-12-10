//! The desktop agents' side of the hub (clients.md): one WebSocket per
//! paired computer, the alerts sent over it, the incident list each one
//! shows, and "at a computer" from what they report.

mod follow;
pub(crate) mod link;
mod send;
mod ws;

pub use follow::follow;
pub use link::{callback_url, LinkCode};
pub use ws::router;

use crate::db::{self, Device};
use lockdown_protocol::HubMessage;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// What goes down one agent's socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    Msg(HubMessage),
    /// Close with code 4000: replaced by a newer connection, or unpaired.
    Replaced,
}

struct Conn {
    id: u64,
    person: i64,
    tx: mpsc::UnboundedSender<Out>,
    in_use: bool,
}

#[derive(Default)]
struct Inner {
    conns: HashMap<String, Conn>,
    next: u64,
    /// Deliveries waiting for the agent's `shown`.
    pending: HashMap<u64, oneshot::Sender<()>>,
    /// Pairing codes not yet swapped for a token.
    codes: HashMap<String, LinkCode>,
    /// Every paired computer and its person, kept here so presence never
    /// waits on the database (it's read inside the engine's transactions).
    paired: HashMap<String, i64>,
}

pub struct AgentHub {
    db: SqlitePool,
    inner: Mutex<Inner>,
    /// How long a delivery waits for the agent to say it's on screen.
    pub shown_timeout: Duration,
}

/// What the hub page shows about a computer right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Live {
    pub in_use: bool,
}

impl AgentHub {
    pub fn new(db: SqlitePool) -> Self {
        AgentHub {
            db,
            inner: Mutex::default(),
            shown_timeout: Duration::from_secs(10),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new connection for a device replaces its earlier one, which is
    /// told to close. Returns its number and what to send on it. A computer
    /// counts as not in use until it says otherwise.
    pub fn attach(&self, d: &Device) -> (u64, mpsc::UnboundedReceiver<Out>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut g = self.lock();
        g.next += 1;
        let id = g.next;
        let conn = Conn {
            id,
            person: d.person_id,
            tx,
            in_use: false,
        };
        if let Some(old) = g.conns.insert(d.id.clone(), conn) {
            let _ = old.tx.send(Out::Replaced);
        }
        (id, rx)
    }

    /// That connection closed (unless a newer one has taken its place).
    pub fn detach(&self, device: &str, id: u64) {
        let mut g = self.lock();
        if g.conns.get(device).is_some_and(|c| c.id == id) {
            g.conns.remove(device);
        }
    }

    /// Reads the paired computers. Call once at start.
    pub async fn load(&self) -> anyhow::Result<()> {
        let all = db::devices(&self.db, None).await?;
        self.lock().paired = all.into_iter().map(|d| (d.id, d.person_id)).collect();
        Ok(())
    }

    pub fn paired(&self, device: &str, person: i64) {
        self.lock().paired.insert(device.into(), person);
    }

    /// Unpaired: forgotten, and its connection is closed.
    pub fn unpaired(&self, device: &str) {
        let mut g = self.lock();
        g.paired.remove(device);
        if let Some(c) = g.conns.remove(device) {
            let _ = c.tx.send(Out::Replaced);
        }
    }

    /// Sends if that computer is connected.
    pub fn send(&self, device: &str, m: HubMessage) -> bool {
        match self.lock().conns.get(device) {
            Some(c) => c.tx.send(Out::Msg(m)).is_ok(),
            None => false,
        }
    }

    /// Every connected computer and its person.
    pub fn connected(&self) -> Vec<(String, i64)> {
        let g = self.lock();
        g.conns.iter().map(|(d, c)| (d.clone(), c.person)).collect()
    }

    pub fn live(&self, device: &str) -> Option<Live> {
        let g = self.lock();
        g.conns.get(device).map(|c| Live { in_use: c.in_use })
    }

    pub fn set_in_use(&self, device: &str, in_use: bool) {
        if let Some(c) = self.lock().conns.get_mut(device) {
            c.in_use = in_use;
        }
    }

    /// Whether this person is at a computer: `None` if they have no paired
    /// computers; otherwise whether any connected one is in use (one that's
    /// off or asleep isn't).
    pub fn at_computer(&self, person: i64) -> Option<bool> {
        let g = self.lock();
        let mut theirs = g.paired.iter().filter(|(_, p)| **p == person).peekable();
        theirs.peek()?;
        Some(theirs.any(|(d, _)| g.conns.get(d).is_some_and(|c| c.in_use)))
    }

    /// Registers a delivery and returns its number and the wait for `shown`.
    fn expect_shown(&self) -> (u64, oneshot::Receiver<()>) {
        let (tx, rx) = oneshot::channel();
        let mut g = self.lock();
        g.next += 1;
        let id = g.next;
        g.pending.insert(id, tx);
        (id, rx)
    }

    fn forget_delivery(&self, id: u64) {
        self.lock().pending.remove(&id);
    }

    pub fn shown(&self, delivery: u64) {
        if let Some(tx) = self.lock().pending.remove(&delivery) {
            let _ = tx.send(());
        }
    }
}

#[cfg(test)]
mod tests;
