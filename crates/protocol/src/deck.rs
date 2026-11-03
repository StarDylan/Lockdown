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
        /// The alarm whose confirmation sheet is open, if any.
        sheet_for: Option<i64>,
    },
}

/// Stream Deck plugin → agent. Actions always go through the agent's
/// sheets: the first press opens one, a second press confirms it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DeckCommand {
    /// A per-alarm key.
    Press { alarm_id: i64 },
    /// The status key: show the alarm list.
    OpenList,
    /// The "All clear" key: opens the hub page's All clear sheet for this
    /// alarm, or for the most severe one (a reason is needed, so it's
    /// done on the page).
    OpenAllClear {
        #[serde(default)]
        alarm_id: Option<i64>,
    },
    /// The "Test alarm" key: opens Settings › Test alarm on the hub page.
    OpenTestAlarm,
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
                    Level::Warning,
                    AlarmState::Acknowledged,
                    true,
                    Some(1_793_000_060_000),
                    1_792_999_000_000,
                ),
            ],
            sheet_for: Some(7),
        };
        assert_eq!(serde_json::to_value(&status).unwrap(), fixture);
        assert_eq!(
            serde_json::from_value::<DeckMessage>(fixture).unwrap(),
            status
        );
    }
}
