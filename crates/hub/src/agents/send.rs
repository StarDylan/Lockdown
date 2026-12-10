//! Deliveries to a computer (notifications.md, "Desktop"): `notify` with the
//! rule's style, confirmed by the agent's `shown`; and `close` once the
//! incident is acknowledged or resolved.

use super::AgentHub;
use crate::db::ContactMethod;
use crate::engine::{Notice, NoticeEvent, Sent};
use crate::model::{Priority, Urgency};
use lockdown_protocol as p;
use lockdown_protocol::{AgentIncident, HubMessage, IncidentStatus, Style};

pub fn style(s: &str) -> Style {
    match s {
        "takeover" => Style::Takeover,
        "banner" => Style::Banner,
        _ => Style::Popup,
    }
}

pub fn urgency(u: Urgency) -> p::Urgency {
    match u {
        Urgency::High => p::Urgency::High,
        Urgency::Low => p::Urgency::Low,
    }
}

pub fn priority(pr: Option<Priority>) -> Option<p::Priority> {
    pr.and_then(|pr| p::Priority::new(pr.0))
}

fn incident(n: &Notice) -> AgentIncident {
    AgentIncident {
        number: n.incident,
        title: n.title.clone(),
        service: n.service.clone(),
        status: IncidentStatus::Triggered,
        urgency: urgency(n.urgency),
        priority: priority(n.priority),
        drill: n.drill,
        acked_by_me: false,
        created_at: n.created_at,
    }
}

impl AgentHub {
    /// Sends one notice to the computer a Desktop contact method names.
    pub async fn deliver(&self, m: &ContactMethod, n: &Notice) -> Sent {
        let device = m.address.as_str();
        if n.event != NoticeEvent::Triggered {
            let close = HubMessage::Close {
                incident: n.incident,
            };
            return match self.send(device, close) {
                true => Sent::Delivered(format!("Closed on {}", m.name)),
                false => Sent::NotConnected(format!("{} isn't connected", m.name)),
            };
        }
        let style = style(&n.style);
        let (delivery, shown) = self.expect_shown();
        let msg = HubMessage::Notify {
            incident: incident(n),
            style,
            sound: style == Style::Takeover,
            delivery,
        };
        if !self.send(device, msg) {
            self.forget_delivery(delivery);
            return Sent::NotConnected(format!("{} isn't connected", m.name));
        }
        match tokio::time::timeout(self.shown_timeout, shown).await {
            Ok(Ok(())) => Sent::Delivered(format!("Shown on {}", m.name)),
            Ok(Err(_)) => Sent::Failed(format!("{} disconnected before showing it", m.name)),
            Err(_) => {
                self.forget_delivery(delivery);
                Sent::Failed(format!(
                    "{} didn't show it within {} seconds",
                    m.name,
                    self.shown_timeout.as_secs()
                ))
            }
        }
    }
}
