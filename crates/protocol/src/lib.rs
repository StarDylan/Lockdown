//! Types shared by the Lockdown hub and the desktop agent.
//!
//! Levels and alarm states are defined here so every component agrees on
//! them. The agent wire messages are a first draft for Phase 3; the hub
//! doesn't serve `/ws/agent` yet.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Alarm severity, set in Grafana with the `severity` label (D13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Info = 0,
    Notice = 1,
    Warning = 2,
    Critical = 3,
    Emergency = 4,
}

impl Level {
    pub const ALL: [Level; 5] = [
        Level::Info,
        Level::Notice,
        Level::Warning,
        Level::Critical,
        Level::Emergency,
    ];

    pub fn number(self) -> u8 {
        self as u8
    }

    pub fn from_number(n: i64) -> Option<Level> {
        Level::ALL.into_iter().find(|l| i64::from(l.number()) == n)
    }

    /// The `severity=` label value.
    pub fn label(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Notice => "notice",
            Level::Warning => "warning",
            Level::Critical => "critical",
            Level::Emergency => "emergency",
        }
    }

    /// Name shown to people, e.g. "Level 3 Critical".
    pub fn display_name(self) -> &'static str {
        match self {
            Level::Info => "Info",
            Level::Notice => "Notice",
            Level::Warning => "Warning",
            Level::Critical => "Critical",
            Level::Emergency => "Emergency",
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Level {} {}", self.number(), self.display_name())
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

    /// Accepts the label value (`critical`), case-insensitively, or the
    /// number (`3`).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let t = s.trim().to_ascii_lowercase();
        Level::ALL
            .into_iter()
            .find(|l| l.label() == t || l.number().to_string() == t)
            .ok_or_else(|| UnknownLevel(s.to_string()))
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
    pub mic_active: bool,
    pub camera_active: bool,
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
    /// Unix milliseconds.
    pub fired_at: i64,
}

/// Hub → agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubMessage {
    /// The full list, sent on connect.
    Snapshot {
        alarms: Vec<AgentAlarm>,
    },
    /// Show an alert for this alarm (toast, popup or takeover by level).
    Alert {
        alarm: AgentAlarm,
    },
    /// An alarm changed (acked, raised, resolved...).
    Update {
        alarm: AgentAlarm,
    },
    Ping,
}

/// Agent → hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentMessage {
    Presence { presence: AgentPresence },
    Ack { alarm_id: i64, note: Option<String> },
    Pong,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_parse_from_labels_and_numbers() {
        assert_eq!("critical".parse::<Level>().unwrap(), Level::Critical);
        assert_eq!("EMERGENCY".parse::<Level>().unwrap(), Level::Emergency);
        assert_eq!("2".parse::<Level>().unwrap(), Level::Warning);
        assert!("fire".parse::<Level>().is_err());
    }

    #[test]
    fn levels_order_by_severity() {
        assert!(Level::Emergency > Level::Critical);
        assert_eq!(Level::from_number(1), Some(Level::Notice));
        assert_eq!(Level::Critical.to_string(), "Level 3 Critical");
    }

    #[test]
    fn messages_are_tagged_json() {
        let m = AgentMessage::Ack {
            alarm_id: 7,
            note: None,
        };
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"type":"ack","alarm_id":7,"note":null}"#
        );
    }
}
