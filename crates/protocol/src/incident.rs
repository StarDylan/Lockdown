//! Incidents as the agents and the Stream Deck see them (`docs/v2/clients.md`):
//! an urgency, a priority, a status and the colour they make together.

use serde::{Deserialize, Serialize};
use std::fmt;

/// High or low urgency (V6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Urgency {
    High,
    Low,
}

impl Urgency {
    pub fn as_str(self) -> &'static str {
        match self {
            Urgency::High => "high",
            Urgency::Low => "low",
        }
    }
}

/// P1 (most urgent) to P5, sent as `"P1"` … `"P5"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Priority(u8);

impl Priority {
    pub fn new(n: u8) -> Option<Priority> {
        (1..=5).contains(&n).then_some(Priority(n))
    }
    pub fn number(self) -> u8 {
        self.0
    }
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "P{}", self.0)
    }
}

impl From<Priority> for String {
    fn from(p: Priority) -> String {
        p.to_string()
    }
}

impl TryFrom<String> for Priority {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        let n = s.trim().trim_start_matches(['P', 'p']).parse().ok();
        n.and_then(Priority::new)
            .ok_or_else(|| format!("unknown priority {s:?}: use P1 to P5"))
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

/// High urgency with P1 or P2 is red, any other high urgency orange, low
/// urgency blue, and resolved green.
pub fn colour(urgency: Urgency, priority: Option<Priority>, status: IncidentStatus) -> Colour {
    match (status, urgency) {
        (IncidentStatus::Resolved, _) => Colour::Green,
        (_, Urgency::Low) => Colour::Blue,
        _ if priority.is_some_and(|p| p.0 <= 2) => Colour::Red,
        _ => Colour::Orange,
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
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub drill: bool,
    /// This computer's person acknowledged it.
    #[serde(default)]
    pub acked_by_me: bool,
    /// Unix milliseconds.
    pub created_at: i64,
}

impl AgentIncident {
    pub fn colour(&self) -> Colour {
        colour(self.urgency, self.priority, self.status)
    }

    /// "P2 · Appliances · #1041", or "High · Appliances · #1041" without a priority.
    pub fn heading(&self) -> String {
        let first = match self.priority {
            Some(p) => p.to_string(),
            None => match self.urgency {
                Urgency::High => "High".into(),
                Urgency::Low => "Low".into(),
            },
        };
        format!("{first} · {} · #{}", self.service, self.number)
    }

    /// Worst first: colour, then priority, then the oldest.
    pub fn rank(&self) -> (std::cmp::Reverse<Colour>, u8, i64) {
        let p = self.priority.map_or(9, |p| p.0);
        (std::cmp::Reverse(self.colour()), p, self.created_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_follow_urgency_and_priority() {
        let p = Priority::new;
        let t = IncidentStatus::Triggered;
        assert_eq!(colour(Urgency::High, p(1), t), Colour::Red);
        assert_eq!(colour(Urgency::High, p(2), t), Colour::Red);
        assert_eq!(colour(Urgency::High, p(3), t), Colour::Orange);
        assert_eq!(colour(Urgency::High, None, t), Colour::Orange);
        assert_eq!(colour(Urgency::Low, p(1), t), Colour::Blue);
        assert_eq!(
            colour(Urgency::High, p(1), IncidentStatus::Resolved),
            Colour::Green
        );
        assert!(Colour::Red > Colour::Orange && Colour::Blue > Colour::Green);
    }

    #[test]
    fn priorities_are_p1_to_p5() {
        assert_eq!(serde_json::to_string(&Priority(2)).unwrap(), r#""P2""#);
        let p: Priority = serde_json::from_str(r#""p4""#).unwrap();
        assert_eq!(p.number(), 4);
        assert!(serde_json::from_str::<Priority>(r#""P6""#).is_err());
        assert_eq!(Priority::new(0), None);
    }
}
