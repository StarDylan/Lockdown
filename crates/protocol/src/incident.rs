//! Incidents as the agents and the Stream Deck see them (`docs/clients.md`):
//! an urgency, a status and the colour they make together.

use serde::{Deserialize, Serialize};

/// How bad an incident is (V43): emergency, urgent, or low ("can wait").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    Low,
    Urgent,
    Emergency,
}

impl Urgency {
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IncidentStatus {
    Triggered,
    Acknowledged,
    Resolved,
}

/// The colour of an incident on every screen. Ordered best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colour {
    Green,
    Blue,
    Orange,
    Red,
}

/// Emergency is red, urgent orange, can wait blue, and resolved green.
pub fn colour(urgency: Urgency, status: IncidentStatus) -> Colour {
    match (status, urgency) {
        (IncidentStatus::Resolved, _) => Colour::Green,
        (_, Urgency::Emergency) => Colour::Red,
        (_, Urgency::Urgent) => Colour::Orange,
        (_, Urgency::Low) => Colour::Blue,
    }
}

/// How an alert looks on a computer: the person's notification rule picks it (V7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Banner,
    Popup,
    Takeover,
}

/// One open incident as the agent lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentIncident {
    pub number: i64,
    pub title: String,
    pub service: String,
    pub status: IncidentStatus,
    pub urgency: Urgency,
    /// This computer's person acknowledged it.
    #[serde(default)]
    pub acked_by_me: bool,
    /// Unix milliseconds.
    pub created_at: i64,
}

impl AgentIncident {
    pub fn colour(&self) -> Colour {
        colour(self.urgency, self.status)
    }

    /// "Urgent · Appliances · #1041".
    pub fn heading(&self) -> String {
        format!(
            "{} · {} · #{}",
            self.urgency.label(),
            self.service,
            self.number
        )
    }

    /// Worst first: colour, then the oldest.
    pub fn rank(&self) -> (std::cmp::Reverse<Colour>, i64) {
        (std::cmp::Reverse(self.colour()), self.created_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_follow_urgency() {
        let t = IncidentStatus::Triggered;
        assert_eq!(colour(Urgency::Emergency, t), Colour::Red);
        assert_eq!(colour(Urgency::Urgent, t), Colour::Orange);
        assert_eq!(colour(Urgency::Low, t), Colour::Blue);
        assert_eq!(
            colour(Urgency::Emergency, IncidentStatus::Resolved),
            Colour::Green
        );
        assert!(Colour::Red > Colour::Orange && Colour::Blue > Colour::Green);
    }
}
