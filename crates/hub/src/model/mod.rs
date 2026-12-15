//! Urgency, severity and statuses (docs/model.md, V43).

use serde::{Deserialize, Serialize};

mod level;
mod notify;
pub use level::Level;
pub use notify::*;

/// How bad an incident is, and so which of a person's rule lists runs
/// (V43). Ordered least to most urgent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    Low,
    Urgent,
    Emergency,
}

impl Urgency {
    /// Most urgent first, as pages list them.
    pub const ALL: [Urgency; 3] = [Urgency::Emergency, Urgency::Urgent, Urgency::Low];
    pub fn as_str(self) -> &'static str {
        match self {
            Urgency::Emergency => "emergency",
            Urgency::Urgent => "urgent",
            Urgency::Low => "low",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Urgency::Emergency => "Emergency",
            Urgency::Urgent => "Urgent",
            Urgency::Low => "Can wait",
        }
    }
    /// What each level is for, under the picker.
    pub fn hint(self) -> &'static str {
        match self {
            Urgency::Emergency => "Wake people up: smoke, water, a door at night.",
            Urgency::Urgent => "Needs someone soon, but not at 3 AM if it can wait.",
            Urgency::Low => "Worth knowing about; handle it when convenient.",
        }
    }
    pub fn parse(s: &str) -> Option<Urgency> {
        match s.trim().to_ascii_lowercase().as_str() {
            "emergency" => Some(Urgency::Emergency),
            "urgent" => Some(Urgency::Urgent),
            "low" => Some(Urgency::Low),
            _ => None,
        }
    }
}

/// The four Events v2 severities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Critical,
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn parse(s: &str) -> Option<Severity> {
        match s.trim().to_ascii_lowercase().as_str() {
            "critical" => Some(Severity::Critical),
            "error" => Some(Severity::Error),
            "warning" => Some(Severity::Warning),
            "info" => Some(Severity::Info),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Critical => "critical",
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }
    /// The fixed severity mapping (model.md, V44).
    pub fn urgency(self) -> Urgency {
        match self {
            Severity::Critical => Urgency::Emergency,
            Severity::Error => Urgency::Urgent,
            Severity::Warning | Severity::Info => Urgency::Low,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Triggered,
    Acknowledged,
    Resolved,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Triggered => "triggered",
            Status::Acknowledged => "acknowledged",
            Status::Resolved => "resolved",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Status::Triggered => "Triggered",
            Status::Acknowledged => "Acknowledged",
            Status::Resolved => "Resolved",
        }
    }
    pub fn parse(s: &str) -> Option<Status> {
        match s {
            "triggered" => Some(Status::Triggered),
            "acknowledged" => Some(Status::Acknowledged),
            "resolved" => Some(Status::Resolved),
            _ => None,
        }
    }
}

/// What a source asks for (api.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Trigger,
    Acknowledge,
    Resolve,
}

impl Action {
    pub fn parse(s: &str) -> Option<Action> {
        match s.trim().to_ascii_lowercase().as_str() {
            "trigger" => Some(Action::Trigger),
            "acknowledge" | "ack" => Some(Action::Acknowledge),
            "resolve" | "resolved" => Some(Action::Resolve),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urgency_parses_and_orders() {
        assert_eq!(Urgency::parse(" Emergency "), Some(Urgency::Emergency));
        assert_eq!(Urgency::parse("high"), None);
        assert!(Urgency::Emergency > Urgency::Urgent && Urgency::Urgent > Urgency::Low);
        assert_eq!(Severity::Critical.urgency(), Urgency::Emergency);
        assert_eq!(Severity::Info.urgency(), Urgency::Low);
    }

    #[test]
    fn actions_accept_alternatives() {
        assert_eq!(Action::parse("ack"), Some(Action::Acknowledge));
        assert_eq!(Action::parse("Resolved"), Some(Action::Resolve));
        assert_eq!(Action::parse("snooze"), None);
    }
}
