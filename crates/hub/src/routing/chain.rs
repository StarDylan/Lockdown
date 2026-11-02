//! What a chain is made of: audiences, filters, channels, and what
//! happens when nobody matches.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Audience {
    /// A named hub person.
    Person {
        id: String,
    },
    /// The alarm's `person` label (`$person`).
    AlarmPerson,
    /// The alarm's `backup` label (`$backup`).
    Backup,
    /// Everyone with this role, e.g. `admin`.
    Role {
        role: String,
    },
    Everyone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    None,
    Home,
    Away,
    AtComputer,
    Awake,
    Free,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Desktop,
    Phone,
    AllDevices,
    /// The computer being used, otherwise the phone.
    WhereYouAre,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    pub audience: Audience,
    #[serde(default = "no_filter")]
    pub filter: Filter,
    pub channel: Channel,
}

fn no_filter() -> Filter {
    Filter::None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IfNobody {
    /// Hold the alarm until someone matches (Follow delivers it).
    Wait,
    Skip,
    /// Everyone's phones.
    Everyone,
}

impl IfNobody {
    pub fn as_str(self) -> &'static str {
        match self {
            IfNobody::Wait => "wait",
            IfNobody::Skip => "skip",
            IfNobody::Everyone => "everyone",
        }
    }
    pub fn parse(s: &str) -> IfNobody {
        match s {
            "wait" => IfNobody::Wait,
            "everyone" => IfNobody::Everyone,
            _ => IfNobody::Skip,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain {
    pub slug: String,
    pub name: String,
    pub targets: Vec<Target>,
    pub if_nobody: IfNobody,
}
