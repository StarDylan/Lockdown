//! Stream Deck plugin <-> local agent (D30, D35).

use crate::AgentAlarm;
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
        /// Every active alarm, highest level first.
        alarms: Vec<AgentAlarm>,
    },
}

/// Stream Deck plugin → agent. The plugin has one key, Status (D56).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DeckCommand {
    /// The status key: open the sheet for the most severe alarm.
    OpenList,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AlarmState, Level};

    /// The Stream Deck plugin's tests read the same file, so the Rust and
    /// TypeScript sides can't drift apart.
    #[test]
    fn status_matches_the_plugins_fixture() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../streamdeck/fixtures/status.json")).unwrap();
        let alarm =
            |id, title: &str, level, state, drill, ack_at: Option<i64>, fired_at| AgentAlarm {
                id,
                title: title.into(),
                level,
                state,
                is_drill: drill,
                acked_by_me: ack_at.is_some(),
                my_ack_at: ack_at,
                held: false,
                fired_at,
            };
        let status = DeckMessage::Status {
            online: true,
            alarms: vec![
                alarm(
                    7,
                    "Smoke in the kitchen",
                    Level::Emergency,
                    AlarmState::Triggered,
                    false,
                    None,
                    1_793_000_000_000,
                ),
                alarm(
                    3,
                    "Freezer warm",
                    Level::Medium,
                    AlarmState::Acknowledged,
                    true,
                    Some(1_793_000_060_000),
                    1_792_999_000_000,
                ),
            ],
        };
        assert_eq!(serde_json::to_value(&status).unwrap(), fixture);
        assert_eq!(
            serde_json::from_value::<DeckMessage>(fixture).unwrap(),
            status
        );
    }
}
