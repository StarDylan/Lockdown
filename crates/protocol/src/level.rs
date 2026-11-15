//! Alarm levels: E Emergency, P-high, P-medium, P-low (D55, D63).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Alarm severity, set in Grafana with the `severity` label (D13, D55,
/// D63): `e` Emergency, `p-high`, `p-medium`, `p-low`.
/// Stored as 1 (P-low) to 4 (E), so a higher number is more severe.
///
/// On the wire to the agents and the Stream Deck the levels keep their
/// older names (`p1`, `p2`, `p3`), so an agent built before D63 still
/// understands a newer hub. People never see those.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Level {
    #[serde(
        rename = "p3",
        alias = "p-low",
        alias = "low",
        alias = "notice",
        alias = "info"
    )]
    Low = 1,
    #[serde(rename = "p2", alias = "p-medium", alias = "medium", alias = "warning")]
    Medium = 2,
    #[serde(rename = "p1", alias = "p-high", alias = "high", alias = "critical")]
    High = 3,
    #[serde(rename = "e", alias = "emergency")]
    Emergency = 4,
}

impl Level {
    /// Least to most severe.
    pub const ALL: [Level; 4] = [Level::Low, Level::Medium, Level::High, Level::Emergency];

    pub fn number(self) -> u8 {
        self as u8
    }

    pub fn from_number(n: i64) -> Option<Level> {
        Level::ALL.into_iter().find(|l| i64::from(l.number()) == n)
    }

    /// The `severity=` label value.
    pub fn label(self) -> &'static str {
        match self {
            Level::Low => "p-low",
            Level::Medium => "p-medium",
            Level::High => "p-high",
            Level::Emergency => "e",
        }
    }

    /// The short code people see on badges: `E`, `P-high`, `P-medium`,
    /// `P-low`.
    pub fn code(self) -> &'static str {
        match self {
            Level::Low => "P-low",
            Level::Medium => "P-medium",
            Level::High => "P-high",
            Level::Emergency => "E",
        }
    }

    /// Name shown to people, e.g. "High priority".
    pub fn display_name(self) -> &'static str {
        match self {
            Level::Low => "Low priority",
            Level::Medium => "Medium priority",
            Level::High => "High priority",
            Level::Emergency => "Emergency",
        }
    }
}

impl fmt::Display for Level {
    /// "E Emergency", "P-high": the P codes already say their name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Level::Emergency => f.write_str("E Emergency"),
            l => f.write_str(l.code()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownLevel(pub String);

impl fmt::Display for UnknownLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unknown level {:?}: use e, p-high, p-medium or p-low",
            self.0
        )
    }
}

impl std::error::Error for UnknownLevel {}

impl FromStr for Level {
    type Err = UnknownLevel;

    /// Accepts the label value (`p-high`), case-insensitively, or its
    /// short form (`high`). The names from before D63 still parse: `p1`
    /// and `critical` are P-high, `p2` and `warning` are P-medium, `p3`,
    /// `notice` and `info` are P-low.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "e" | "emergency" => Level::Emergency,
            "p-high" | "high" | "p1" | "critical" => Level::High,
            "p-medium" | "p-med" | "medium" | "p2" | "warning" => Level::Medium,
            "p-low" | "low" | "p3" | "notice" | "info" => Level::Low,
            _ => return Err(UnknownLevel(s.to_string())),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_parse_from_labels_and_numbers() {
        assert_eq!("p-high".parse::<Level>().unwrap(), Level::High);
        assert_eq!("P-Medium".parse::<Level>().unwrap(), Level::Medium);
        assert_eq!("low".parse::<Level>().unwrap(), Level::Low);
        // The names from before D63.
        assert_eq!("p1".parse::<Level>().unwrap(), Level::High);
        assert_eq!("p2".parse::<Level>().unwrap(), Level::Medium);
        assert_eq!("critical".parse::<Level>().unwrap(), Level::High);
        assert_eq!("E".parse::<Level>().unwrap(), Level::Emergency);
        assert_eq!("emergency".parse::<Level>().unwrap(), Level::Emergency);
        assert_eq!("warning".parse::<Level>().unwrap(), Level::Medium);
        assert_eq!("info".parse::<Level>().unwrap(), Level::Low);
        assert!("fire".parse::<Level>().is_err());
        assert!("3".parse::<Level>().is_err());
    }

    #[test]
    fn levels_order_by_severity() {
        assert!(Level::Emergency > Level::High);
        assert_eq!(Level::from_number(2), Some(Level::Medium));
        assert_eq!(Level::from_number(0), None);
        assert_eq!(Level::High.to_string(), "P-high");
        assert_eq!(Level::Emergency.to_string(), "E Emergency");
        assert_eq!(Level::Medium.label(), "p-medium");
        // The wire keeps the older names, and reads the new ones.
        assert_eq!(serde_json::to_string(&Level::High).unwrap(), r#""p1""#);
        assert_eq!(
            serde_json::from_str::<Level>(r#""p-high""#).unwrap(),
            Level::High
        );
        assert_eq!(Level::Emergency.code(), "E");
    }
}
