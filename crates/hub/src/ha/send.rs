//! Deliveries through Home Assistant and presence from its entities
//! (homeassistant.md, "Notifications sent through HA"). Desktops and "at a
//! computer" are the agents' job (`crate::outside` sends them there).

use super::{CallError, HaHub};
use crate::db::{self, ContactMethod};
use crate::engine::{Notice, NoticeEvent, Notifier, Presence, Sent};
use crate::model::{MethodKind, Signal};
use futures_util::future::BoxFuture;
use serde_json::{json, Value};

/// "P2 · Appliances · #1041".
fn heading(n: &Notice) -> String {
    let mut parts = vec![];
    if let Some(p) = n.priority {
        parts.push(p.label().to_string());
    }
    parts.push(n.service.clone());
    parts.push(format!("#{}", n.incident));
    parts.join(" · ")
}

fn tag(n: &Notice) -> String {
    format!("lockdown-{}", n.incident)
}

/// The call that delivers a notice to a contact method, or `None` when
/// there's nothing to send (a notify service isn't told about acks).
pub fn call_for(m: &ContactMethod, n: &Notice) -> Option<(String, Value)> {
    let kind = m.kind();
    if kind == MethodKind::Script {
        let vars = json!({
            "incident": n.incident,
            "number": n.incident,
            "title": n.title,
            "urgency": n.urgency.as_str(),
            "priority": n.priority.map(|p| p.label()),
            "service": n.service,
            "url": n.url,
            "drill": n.drill,
            "event": n.event,
        });
        let data = json!({"entity_id": m.address, "variables": vars});
        return Some(("script.turn_on".into(), data));
    }
    let service = m.address.clone();
    if n.event != NoticeEvent::Triggered {
        return match kind {
            MethodKind::Push => Some((
                service,
                json!({"message": "clear_notification", "data": {"tag": tag(n)}}),
            )),
            _ => None,
        };
    }
    if kind != MethodKind::Push {
        return Some((service, json!({"message": n.title, "title": heading(n)})));
    }
    let level = match n.style.as_str() {
        "quiet" => "passive",
        "time_sensitive" => "time-sensitive",
        _ => "critical",
    };
    let mut push = json!({"interruption-level": level});
    if level == "critical" {
        push["sound"] = json!({"name": "default", "critical": 1, "volume": 1.0});
    }
    let data = json!({
        "tag": tag(n),
        "group": "lockdown",
        "url": n.url,
        "push": push,
        "actions": [
            {"action": format!("LOCKDOWN_ACK_{}_{}", n.incident, m.id), "title": "Acknowledge"},
            {"action": "URI", "title": "Open", "uri": n.url},
        ],
    });
    Some((
        service,
        json!({"message": n.title, "title": heading(n), "data": data}),
    ))
}

impl Notifier for HaHub {
    fn send<'a>(&'a self, m: &'a ContactMethod, n: &'a Notice) -> BoxFuture<'a, Sent> {
        Box::pin(async move {
            if m.kind() == MethodKind::Desktop {
                return Sent::NotConnected("desktops are reached through their agent".into());
            }
            let Some((service, data)) = call_for(m, n) else {
                return Sent::Delivered("Nothing to send".into());
            };
            match self.call(&service, data).await {
                Ok(()) if m.kind() == MethodKind::Script => {
                    Sent::Delivered(format!("Ran {} in Home Assistant", m.address))
                }
                Ok(()) => Sent::Delivered(format!("Sent through Home Assistant ({service})")),
                Err(CallError::NotConnected) => {
                    Sent::NotConnected("Home Assistant isn't connected".into())
                }
                Err(CallError::Failed(e)) => Sent::Failed(format!("Home Assistant said: {e}")),
            }
        })
    }
}

impl Presence for HaHub {
    fn signal<'a>(&'a self, person: i64, s: Signal) -> BoxFuture<'a, Option<bool>> {
        Box::pin(async move {
            // At a computer comes from the desktop agents.
            if s == Signal::AtComputer {
                return None;
            }
            let source = db::presence_source(&self.db, person, s).await.ok()??;
            let state = self.state(&source.entity_id)?;
            if matches!(state.as_str(), "unknown" | "unavailable" | "") {
                return None;
            }
            Some(source.is_yes(&state))
        })
    }
}
