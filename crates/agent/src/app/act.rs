//! What this computer's person does to an incident: acknowledge or resolve
//! it, and what that closes on screen.

use super::view::{Alerted, RESOLVED_FOR};
use super::{with_app, App};
use crate::net::Cmd;
use lockdown_protocol::{AgentIncident, AgentMessage, IncidentStatus, Style};

impl App {
    /// A Resolved rule (V59): a green banner for the resolved incident,
    /// which closes by itself after a minute.
    pub(super) fn told_resolved(&mut self, incident: AgentIncident) {
        let n = incident.number;
        let a = Alerted {
            incident,
            style: Style::Banner,
            sound: false,
        };
        self.alerted.insert(n, a);
        slint::Timer::single_shot(RESOLVED_FOR, move || {
            with_app(move |app| {
                let done = app.alerted.get(&n).map(|a| a.incident.status);
                if done == Some(IncidentStatus::Resolved) {
                    app.alerted.remove(&n);
                    app.changed();
                }
            })
        });
    }

    /// Closes an incident's alert; a takeover leaves the frame.
    pub(super) fn close(&mut self, n: i64) {
        if let Some(a) = self.alerted.remove(&n) {
            if a.style == Style::Takeover {
                self.framed.insert(n);
            }
        }
    }

    /// A window of this logical size, centered on the main monitor.
    pub fn centered(&self, w: f64, h: f64) -> Option<crate::ui::Place> {
        let m = self.mons.iter().find(|m| m.primary).or(self.mons.first())?;
        let (w, h) = (m.px(w), m.px(h));
        Some(m.place([m.x + (m.w - w) / 2, m.y + (m.h - h) / 3, w, h]))
    }

    /// Sends an ack or a resolve. Offline, it can't be sent, so the
    /// alert stays and says why.
    pub fn act(&mut self, n: i64, resolve: bool) -> Result<(), String> {
        if !self.online() {
            return Err(
                "Not connected to the hub, so this can't be sent yet. Lockdown keeps trying."
                    .into(),
            );
        }
        let m = match resolve {
            true => AgentMessage::Resolve { incident: n },
            false => AgentMessage::Ack { incident: n },
        };
        let _ = self.net.send(Cmd::Send(m));
        // Show it straight away; the hub's close and next list confirm it.
        self.close(n);
        if resolve {
            self.framed.remove(&n);
            self.incidents.retain(|i| i.number != n);
        } else if let Some(i) = self.incidents.iter_mut().find(|i| i.number == n) {
            i.status = IncidentStatus::Acknowledged;
            i.acked_by_me = true;
        }
        self.changed();
        Ok(())
    }
}
