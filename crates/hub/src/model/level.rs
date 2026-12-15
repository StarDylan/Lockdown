//! Which of a person's rule lists a rule is in: one per urgency, and
//! Resolved, for being told that an incident they were alerted about has
//! resolved (notifications.md, V59).

use super::Urgency;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Emergency,
    Urgent,
    Low,
    Resolved,
}

impl Level {
    /// As the person's page lists them.
    pub const ALL: [Level; 4] = [Level::Emergency, Level::Urgent, Level::Low, Level::Resolved];
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Emergency => "emergency",
            Level::Urgent => "urgent",
            Level::Low => "low",
            Level::Resolved => "resolved",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Level::Resolved => "Resolved",
            l => l.urgency().map_or("", Urgency::label),
        }
    }
    pub fn parse(s: &str) -> Option<Level> {
        match s.trim().to_ascii_lowercase().as_str() {
            "resolved" => Some(Level::Resolved),
            u => Urgency::parse(u).map(Level::from),
        }
    }
    /// The urgency whose incidents this list is for; none for Resolved.
    pub fn urgency(self) -> Option<Urgency> {
        match self {
            Level::Emergency => Some(Urgency::Emergency),
            Level::Urgent => Some(Urgency::Urgent),
            Level::Low => Some(Urgency::Low),
            Level::Resolved => None,
        }
    }
    pub fn is_resolved(self) -> bool {
        self == Level::Resolved
    }
}

impl From<Urgency> for Level {
    fn from(u: Urgency) -> Level {
        match u {
            Urgency::Emergency => Level::Emergency,
            Urgency::Urgent => Level::Urgent,
            Urgency::Low => Level::Low,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_round_trip() {
        for l in Level::ALL {
            assert_eq!(Level::parse(l.as_str()), Some(l));
        }
        assert_eq!(Level::Low.label(), "Can wait");
        assert_eq!(Level::Resolved.urgency(), None);
        assert_eq!(Level::parse("high"), None);
    }
}
