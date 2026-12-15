//! What the engine needs from the world: a way to send notifications and a
//! way to read people's presence. The hub wires in Home Assistant and the
//! desktop agents (`crate::outside`); until then every delivery is "not
//! connected" and every signal is unknown.

use crate::db::ContactMethod;
use crate::model::{MethodKind, Signal, Urgency};
use futures_util::future::BoxFuture;
use serde::Serialize;

/// Why a notification is going out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoticeEvent {
    Triggered,
    Acknowledged,
    /// The incident resolved: close and clear what was sent for it.
    Resolved,
    /// A Resolved rule telling someone it resolved (V59).
    #[serde(rename = "resolved_notice")]
    ResolvedNotice,
}

/// What a contact method is told (notifications.md, "Notifications going out").
#[derive(Debug, Clone, Serialize)]
pub struct Notice {
    pub event: NoticeEvent,
    pub incident: i64,
    pub title: String,
    pub service: String,
    pub urgency: Urgency,
    /// When the incident was created, Unix milliseconds.
    pub created_at: i64,
    pub url: String,
    pub person: String,
    pub style: String,
}

/// What became of one delivery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    /// Delivered; the text says where, e.g. "Shown on Dylan's MacBook Pro".
    Delivered(String),
    Failed(String),
    NotConnected(String),
}

impl Sent {
    pub fn result(&self) -> &'static str {
        match self {
            Sent::Delivered(_) => "sent",
            Sent::Failed(_) => "failed",
            Sent::NotConnected(_) => "not_connected",
        }
    }
}

pub trait Notifier: Send + Sync {
    fn send<'a>(&'a self, method: &'a ContactMethod, notice: &'a Notice) -> BoxFuture<'a, Sent>;
}

/// Presence for a person: `None` when the signal isn't set up or can't be read.
pub trait Presence: Send + Sync {
    fn signal<'a>(&'a self, person: i64, signal: Signal) -> BoxFuture<'a, Option<bool>>;
}

/// The stand-in until something is connected.
pub struct Unconnected;

impl Notifier for Unconnected {
    fn send<'a>(&'a self, method: &'a ContactMethod, _: &'a Notice) -> BoxFuture<'a, Sent> {
        let why = match method.kind() {
            MethodKind::Desktop => "the desktop agent isn't connected",
            _ => "Home Assistant isn't connected",
        };
        Box::pin(async move { Sent::NotConnected(why.into()) })
    }
}

impl Presence for Unconnected {
    fn signal<'a>(&'a self, _: i64, _: Signal) -> BoxFuture<'a, Option<bool>> {
        Box::pin(async { None })
    }
}

/// Test senders: records every notice and answers from a table.
#[cfg(test)]
pub mod fake {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct FakeOutside {
        pub sent: Mutex<Vec<(String, Notice)>>,
        pub presence: Mutex<HashMap<(i64, &'static str), bool>>,
        /// Contact method names that fail.
        pub failing: Mutex<Vec<String>>,
    }

    impl FakeOutside {
        /// (contact method name, event, incident) for every notice so far.
        pub fn log(&self) -> Vec<(String, NoticeEvent, i64)> {
            let sent = self.sent.lock().unwrap();
            sent.iter()
                .map(|(m, n)| (m.clone(), n.event, n.incident))
                .collect()
        }
        pub fn set(&self, person: i64, signal: Signal, value: bool) {
            let mut p = self.presence.lock().unwrap();
            p.insert((person, signal.as_str()), value);
        }
        pub fn clear(&self) {
            self.sent.lock().unwrap().clear();
        }
    }

    impl Notifier for FakeOutside {
        fn send<'a>(&'a self, m: &'a ContactMethod, n: &'a Notice) -> BoxFuture<'a, Sent> {
            self.sent.lock().unwrap().push((m.name.clone(), n.clone()));
            let fails = self.failing.lock().unwrap().contains(&m.name);
            Box::pin(async move {
                if fails {
                    Sent::Failed("Home Assistant said no".into())
                } else {
                    Sent::Delivered("Delivered".into())
                }
            })
        }
    }

    impl Presence for FakeOutside {
        fn signal<'a>(&'a self, person: i64, s: Signal) -> BoxFuture<'a, Option<bool>> {
            let v = self
                .presence
                .lock()
                .unwrap()
                .get(&(person, s.as_str()))
                .copied();
            Box::pin(async move { v })
        }
    }
}
