//! The hub's senders and presence: desktops go to the agents, everything
//! else through Home Assistant; "at a computer" comes from the agents and
//! the other signals from Home Assistant's entities.

use crate::agents::AgentHub;
use crate::db::ContactMethod;
use crate::engine::{Notice, Notifier, Presence, Sent};
use crate::model::{MethodKind, Signal};
use futures_util::future::BoxFuture;
use std::sync::Arc;

pub struct Outside {
    pub ha: Arc<dyn Notifier>,
    pub ha_presence: Arc<dyn Presence>,
    pub agents: Arc<AgentHub>,
}

impl Notifier for Outside {
    fn send<'a>(&'a self, m: &'a ContactMethod, n: &'a Notice) -> BoxFuture<'a, Sent> {
        match m.kind() {
            MethodKind::Desktop => Box::pin(self.agents.deliver(m, n)),
            _ => self.ha.send(m, n),
        }
    }
}

impl Presence for Outside {
    fn signal<'a>(&'a self, person: i64, s: Signal) -> BoxFuture<'a, Option<bool>> {
        match s {
            Signal::AtComputer => {
                let v = self.agents.at_computer(person);
                Box::pin(async move { v })
            }
            _ => self.ha_presence.signal(person, s),
        }
    }
}
