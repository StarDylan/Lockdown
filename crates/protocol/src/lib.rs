//! Types shared by the Lockdown hub and the desktop agent.
//!
//! Levels and alarm states are defined here so every component agrees on
//! them. The agent's sign-in (D47) and its WebSocket messages are here
//! too, so the hub and the agent can't drift apart.

mod deck;

pub use deck::*;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Alarm severity, set in Grafana with the `severity` label (D13, D55):
/// `e` Emergency, `p1` Critical, `p2` High priority, `p3` Low priority.
/// Stored as 1 (P3) to 4 (E), so a higher number is more severe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Level {
    #[serde(rename = "p3", alias = "low", alias = "notice", alias = "info")]
    Low = 1,
    #[serde(rename = "p2", alias = "high", alias = "warning")]
    High = 2,
    #[serde(rename = "p1", alias = "critical")]
    Critical = 3,
    #[serde(rename = "e", alias = "emergency")]
    Emergency = 4,
}

impl Level {
    /// Least to most severe.
    pub const ALL: [Level; 4] = [Level::Low, Level::High, Level::Critical, Level::Emergency];

    pub fn number(self) -> u8 {
        self as u8
    }

    pub fn from_number(n: i64) -> Option<Level> {
        Level::ALL.into_iter().find(|l| i64::from(l.number()) == n)
    }

    /// The `severity=` label value.
    pub fn label(self) -> &'static str {
        match self {
            Level::Low => "p3",
            Level::High => "p2",
            Level::Critical => "p1",
            Level::Emergency => "e",
        }
    }

    /// The short code people see on badges: `E`, `P1`, `P2`, `P3`.
    pub fn code(self) -> &'static str {
        match self {
            Level::Low => "P3",
            Level::High => "P2",
            Level::Critical => "P1",
            Level::Emergency => "E",
        }
    }

    /// Name shown to people, e.g. "Critical".
    pub fn display_name(self) -> &'static str {
        match self {
            Level::Low => "Low priority",
            Level::High => "High priority",
            Level::Critical => "Critical",
            Level::Emergency => "Emergency",
        }
    }
}

impl fmt::Display for Level {
    /// "P1 Critical", "E Emergency".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.code(), self.display_name())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownLevel(pub String);

impl fmt::Display for UnknownLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown severity {:?}", self.0)
    }
}

impl std::error::Error for UnknownLevel {}

impl FromStr for Level {
    type Err = UnknownLevel;

    /// Accepts the label value (`p1`), case-insensitively, or the level's
    /// name (`critical`). The old five-level names still parse: `warning`
    /// is P2, `notice` and `info` are P3.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "e" | "emergency" => Level::Emergency,
            "p1" | "critical" => Level::Critical,
            "p2" | "high" | "warning" => Level::High,
            "p3" | "low" | "notice" | "info" => Level::Low,
            _ => return Err(UnknownLevel(s.to_string())),
        })
    }
}

/// PagerDuty-style alarm state (`alarm-lifecycle.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlarmState {
    Triggered,
    Acknowledged,
    Resolved,
}

impl AlarmState {
    pub fn as_str(self) -> &'static str {
        match self {
            AlarmState::Triggered => "triggered",
            AlarmState::Acknowledged => "acknowledged",
            AlarmState::Resolved => "resolved",
        }
    }
}

impl FromStr for AlarmState {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "triggered" => Ok(AlarmState::Triggered),
            "acknowledged" => Ok(AlarmState::Acknowledged),
            "resolved" => Ok(AlarmState::Resolved),
            other => Err(format!("unknown alarm state {other:?}")),
        }
    }
}

/// What a computer reports about its user (`desktop-agent.md`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPresence {
    /// Input in the last 5 minutes and the screen unlocked.
    pub in_use: bool,
}

/// One alarm as the agent shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAlarm {
    pub id: i64,
    pub title: String,
    pub level: Level,
    pub state: AlarmState,
    pub is_drill: bool,
    /// Whether this computer's person has acked.
    pub acked_by_me: bool,
    /// When they acked (Unix milliseconds), for "acked by you 5:31 PM".
    #[serde(default)]
    pub my_ack_at: Option<i64>,
    /// Held quiet by `depends` while its parent is active.
    #[serde(default)]
    pub held: bool,
    /// Unix milliseconds.
    pub fired_at: i64,
}

/// Hub → agent, over `GET /ws/agent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubMessage {
    /// First message after connecting: who this computer belongs to.
    Welcome {
        device_id: String,
        device_name: String,
        person_name: String,
    },
    /// Every active alarm (D25: everyone sees every alarm). Sent on
    /// connect and again whenever the list changes; an alarm missing from
    /// it has resolved.
    Snapshot {
        alarms: Vec<AgentAlarm>,
    },
    /// Show an alert for this alarm (toast, popup or takeover by level).
    Alert {
        alarm: AgentAlarm,
    },
    Ping,
}

/// Agent → hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentMessage {
    /// Sent once after connecting.
    Hello {
        version: String,
        /// `macos` or `windows`.
        os: String,
        has_stream_deck: bool,
    },
    /// Sent only when it changes (D48).
    Presence {
        presence: AgentPresence,
    },
    /// The alarms on screen right now (toast, popup, takeover or bar).
    Showing {
        alarm_ids: Vec<i64>,
    },
    Ack {
        alarm_id: i64,
    },
    Pong,
}

// ---------------------------------------------------------------- sign-in (D47)
//
// 1. The agent listens on a loopback port and opens the system browser at
//    `<hub>/devices/link?name=…&os=…&port=…&state=…&challenge=…`, where
//    `challenge` is the base64url SHA-256 of a random `verifier`.
// 2. The person signs in to the hub page (OIDC) if they aren't already,
//    and confirms. The hub redirects the browser to
//    `http://127.0.0.1:<port>/lockdown-callback?code=…&state=…`.
// 3. The agent posts `TokenRequest` as JSON to `/devices/token` and gets
//    its long-lived token, sent as `Authorization: Bearer …` on
//    `/ws/agent`. Only the token's hash is stored on the hub.

pub const LINK_PATH: &str = "/devices/link";
pub const TOKEN_PATH: &str = "/devices/token";
pub const WS_PATH: &str = "/ws/agent";
pub const CALLBACK_PATH: &str = "/lockdown-callback";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRequest {
    pub code: String,
    pub verifier: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenResponse {
    pub device_id: String,
    pub token: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_parse_from_labels_and_numbers() {
        assert_eq!("p1".parse::<Level>().unwrap(), Level::Critical);
        assert_eq!("E".parse::<Level>().unwrap(), Level::Emergency);
        assert_eq!("emergency".parse::<Level>().unwrap(), Level::Emergency);
        assert_eq!("warning".parse::<Level>().unwrap(), Level::High);
        assert_eq!("info".parse::<Level>().unwrap(), Level::Low);
        assert!("fire".parse::<Level>().is_err());
        assert!("3".parse::<Level>().is_err());
    }

    #[test]
    fn levels_order_by_severity() {
        assert!(Level::Emergency > Level::Critical);
        assert_eq!(Level::from_number(2), Some(Level::High));
        assert_eq!(Level::from_number(0), None);
        assert_eq!(Level::Critical.to_string(), "P1 Critical");
        assert_eq!(Level::Emergency.code(), "E");
    }

    #[test]
    fn messages_are_tagged_json() {
        let m = AgentMessage::Ack { alarm_id: 7 };
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"type":"ack","alarm_id":7}"#
        );
        // An older agent still sends a note; it's ignored.
        let old: AgentMessage =
            serde_json::from_str(r#"{"type":"ack","alarm_id":7,"note":"hi"}"#).unwrap();
        assert_eq!(old, m);
        let h: AgentMessage =
            serde_json::from_str(r#"{"type":"showing","alarm_ids":[3,4]}"#).unwrap();
        assert_eq!(
            h,
            AgentMessage::Showing {
                alarm_ids: vec![3, 4]
            }
        );
    }

    #[test]
    fn older_alarms_without_ack_time_still_parse() {
        let a: AgentAlarm = serde_json::from_str(
            r#"{"id":1,"title":"Smoke","level":"emergency","state":"triggered","is_drill":false,"acked_by_me":false,"fired_at":0}"#,
        )
        .unwrap();
        assert_eq!(a.my_ack_at, None);
        assert_eq!(a.level, Level::Emergency);
        let d: DeckCommand = serde_json::from_str(r#"{"type":"open_list"}"#).unwrap();
        assert_eq!(d, DeckCommand::OpenList);
    }
}
