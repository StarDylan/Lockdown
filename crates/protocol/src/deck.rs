//! Stream Deck plugin <-> local agent (D30, D35).

use crate::{AgentIncident, Colour, IncidentStatus};
use serde::{Deserialize, Serialize};

// The Stream Deck plugin talks only to the local agent, over a WebSocket on
// `127.0.0.1`. The agent writes `{"port": …, "key": "…"}` to
// `DECK_FILE` in its config directory (readable only by the user); the
// plugin connects to `ws://127.0.0.1:<port>/?key=<key>`.

pub const DECK_FILE: &str = "streamdeck.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckFile {
    pub port: u16,
    pub key: String,
}

/// Agent → Stream Deck plugin. Sent on connect and whenever it changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DeckMessage {
    Status {
        /// Connected to the hub.
        online: bool,
        /// Open incidents by status.
        triggered: usize,
        acknowledged: usize,
        /// The worst colour among triggered incidents, or among
        /// acknowledged ones when none is triggered; none when all is clear.
        colour: Option<Colour>,
        /// The newest open incident's title.
        newest: Option<String>,
    },
}

impl DeckMessage {
    pub fn status(online: bool, incidents: &[AgentIncident]) -> DeckMessage {
        let open: Vec<&AgentIncident> = incidents
            .iter()
            .filter(|i| i.status != IncidentStatus::Resolved)
            .collect();
        let of = |s: IncidentStatus| open.iter().filter(move |i| i.status == s);
        let triggered = of(IncidentStatus::Triggered).count();
        let colour = if triggered > 0 {
            of(IncidentStatus::Triggered).map(|i| i.colour()).max()
        } else {
            open.iter().map(|i| i.colour()).max()
        };
        DeckMessage::Status {
            online,
            triggered,
            acknowledged: open.len() - triggered,
            colour,
            newest: open
                .iter()
                .max_by_key(|i| (i.created_at, i.number))
                .map(|i| i.title.clone()),
        }
    }
}

/// Stream Deck plugin → agent. The plugin has one key, Status (D56).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DeckCommand {
    /// The status key: open the sheet for the worst open incident.
    OpenList,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Priority, Urgency};

    fn incident(
        n: i64,
        title: &str,
        status: IncidentStatus,
        urgency: Urgency,
        p: u8,
    ) -> AgentIncident {
        AgentIncident {
            number: n,
            title: title.into(),
            service: "Home".into(),
            status,
            urgency,
            priority: Priority::new(p),
            drill: false,
            acked_by_me: false,
            created_at: n * 1000,
        }
    }

    /// The Stream Deck plugin's tests read the same file, so the Rust and
    /// TypeScript sides can't drift apart.
    #[test]
    fn status_matches_the_plugins_fixture() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../streamdeck/fixtures/status.json")).unwrap();
        let status = DeckMessage::status(
            true,
            &[
                incident(
                    1041,
                    "Smoke in the kitchen",
                    IncidentStatus::Triggered,
                    Urgency::High,
                    1,
                ),
                incident(
                    1042,
                    "Freezer warm",
                    IncidentStatus::Acknowledged,
                    Urgency::Low,
                    3,
                ),
            ],
        );
        assert_eq!(serde_json::to_value(&status).unwrap(), fixture);
        assert_eq!(
            serde_json::from_value::<DeckMessage>(fixture).unwrap(),
            status
        );
    }

    #[test]
    fn colour_is_the_worst_triggered_one() {
        let acked_red = incident(1, "a", IncidentStatus::Acknowledged, Urgency::High, 1);
        let blue = incident(2, "b", IncidentStatus::Triggered, Urgency::Low, 1);
        let DeckMessage::Status { colour, .. } =
            DeckMessage::status(true, &[acked_red.clone(), blue]);
        assert_eq!(colour, Some(Colour::Blue));
        let DeckMessage::Status { colour, .. } = DeckMessage::status(true, &[acked_red]);
        assert_eq!(colour, Some(Colour::Red));
        let DeckMessage::Status { colour, newest, .. } = DeckMessage::status(false, &[]);
        assert_eq!((colour, newest), (None, None));
    }
}
