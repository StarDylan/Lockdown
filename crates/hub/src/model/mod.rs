//! Urgency, priority, severity and statuses (docs/v2/model.md, V6).

use serde::{Deserialize, Serialize};

mod notify;
pub use notify::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    Low,
    High,
}

impl Urgency {
    pub fn as_str(self) -> &'static str {
        match self {
            Urgency::High => "high",
            Urgency::Low => "low",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Urgency::High => "High",
            Urgency::Low => "Low",
        }
    }
    pub fn parse(s: &str) -> Option<Urgency> {
        match s.trim().to_ascii_lowercase().as_str() {
            "high" => Some(Urgency::High),
            "low" => Some(Urgency::Low),
            _ => None,
        }
    }
}

/// P1 (worst) to P5, stored as 1 to 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Priority(pub u8);

impl Priority {
    /// "P2", "p2", "2".
    pub fn parse(s: &str) -> Option<Priority> {
        let s = s.trim();
        let digits = s.strip_prefix(['P', 'p']).unwrap_or(s);
        match digits.parse::<u8>() {
            Ok(n @ 1..=5) => Some(Priority(n)),
            _ => None,
        }
    }
    pub fn from_db(n: Option<i64>) -> Option<Priority> {
        n.and_then(|n| u8::try_from(n).ok())
            .filter(|n| (1..=5).contains(n))
            .map(Priority)
    }
    pub fn label(self) -> String {
        format!("P{}", self.0)
    }
    /// The worse (lower-numbered) of two priorities, where none is the least.
    pub fn worst(a: Option<Priority>, b: Option<Priority>) -> Option<Priority> {
        match (a, b) {
            (Some(x), Some(y)) => Some(Priority(x.0.min(y.0))),
            (x, None) => x,
            (None, y) => y,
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
    /// The default severity mapping (model.md). Each service can edit its own (`SeverityMap`).
    pub fn mapping(self) -> (Urgency, Priority) {
        match self {
            Severity::Critical => (Urgency::High, Priority(2)),
            Severity::Error => (Urgency::High, Priority(3)),
            Severity::Warning => (Urgency::Low, Priority(4)),
            Severity::Info => (Urgency::Low, Priority(5)),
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
    fn priorities_parse_loosely() {
        assert_eq!(Priority::parse("P1"), Some(Priority(1)));
        assert_eq!(Priority::parse("p5"), Some(Priority(5)));
        assert_eq!(Priority::parse(" 3 "), Some(Priority(3)));
        assert_eq!(Priority::parse("P6"), None);
        assert_eq!(Priority::parse("high"), None);
    }

    #[test]
    fn worst_priority_wins() {
        let (p2, p4) = (Some(Priority(2)), Some(Priority(4)));
        assert_eq!(Priority::worst(p4, p2), p2);
        assert_eq!(Priority::worst(None, p4), p4);
        assert_eq!(Priority::worst(None, None), None);
        assert!(Urgency::High > Urgency::Low);
    }

    #[test]
    fn actions_accept_alternatives() {
        assert_eq!(Action::parse("ack"), Some(Action::Acknowledge));
        assert_eq!(Action::parse("Resolved"), Some(Action::Resolve));
        assert_eq!(Action::parse("snooze"), None);
    }
}
