//! Who an alarm goes to and how each person is told, PagerDuty-style
//! (D55, `docs/routing.md`).
//!
//! An **escalation policy** (picked with the `policy` label) is a list of
//! layers. Each layer names people; if nobody has acknowledged when the
//! layer's wait is up, the next layer runs. Everyone a layer reaches then
//! follows their own **notification rules** for the alarm's level: "right
//! away, push my phone; right away, my desktop; after 5 minutes, push my
//! phone again". Nothing repeats beyond those rules.

use crate::db::PersonRow;
use lockdown_protocol::Level;
use serde::{Deserialize, Serialize};

/// Who a layer notifies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Everyone,
    Person {
        id: String,
    },
    /// Everyone with this role, e.g. `admin`.
    Role {
        role: String,
    },
    /// The alarm's `person` label.
    AlarmPerson,
    /// The alarm's `backup` label.
    Backup,
}

impl Target {
    /// How the policy page and timeline name it.
    pub fn describe(&self, people: &[PersonRow]) -> String {
        match self {
            Target::Everyone => "Everyone".into(),
            Target::Person { id } => people
                .iter()
                .find(|p| &p.id == id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| id.clone()),
            Target::Role { role } if role == "admin" => "Admins".into(),
            Target::Role { role } => format!("Role: {role}"),
            Target::AlarmPerson => "Person on the alarm".into(),
            Target::Backup => "Their backup".into(),
        }
    }

    /// The form value: `everyone`, `person:dylan`, `role:admin`, `$person`, `$backup`.
    pub fn code(&self) -> String {
        match self {
            Target::Everyone => "everyone".into(),
            Target::Person { id } => format!("person:{id}"),
            Target::Role { role } => format!("role:{role}"),
            Target::AlarmPerson => "$person".into(),
            Target::Backup => "$backup".into(),
        }
    }

    pub fn parse(s: &str) -> Option<Target> {
        let s = s.trim();
        Some(match s {
            "everyone" => Target::Everyone,
            "$person" => Target::AlarmPerson,
            "$backup" => Target::Backup,
            _ => {
                let (kind, value) = s.split_once(':').filter(|(_, v)| !v.is_empty())?;
                match kind {
                    "person" => Target::Person { id: value.into() },
                    "role" => Target::Role { role: value.into() },
                    _ => return None,
                }
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layer {
    pub targets: Vec<Target>,
    /// Minutes to wait for an acknowledgement before the next layer runs.
    pub after_minutes: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub slug: String,
    pub name: String,
    pub layers: Vec<Layer>,
}

impl Policy {
    /// When each layer starts, in minutes from the alarm firing.
    pub fn starts(&self) -> Vec<i64> {
        let mut at = 0;
        self.layers
            .iter()
            .map(|l| {
                let start = at;
                at += l.after_minutes.max(0);
                start
            })
            .collect()
    }
}

/// The alarm fields targets depend on.
pub struct AlarmCtx<'a> {
    pub person: Option<&'a str>,
    pub backup: Option<&'a str>,
}

/// The people a layer reaches, in name order. A layer that reaches nobody
/// (say `$person` isn't set) goes to everyone instead, so an alarm is
/// never lost (`routing.md` § Safety rules).
pub fn resolve(layer: &Layer, alarm: &AlarmCtx, people: &[PersonRow]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut add = |id: &str| {
        if people.iter().any(|p| p.id == id) && !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
    };
    for t in &layer.targets {
        match t {
            Target::Everyone => people.iter().for_each(|p| add(&p.id)),
            Target::Person { id } => add(id),
            Target::Role { role } => people
                .iter()
                .filter(|p| p.role_list().iter().any(|r| r == role))
                .for_each(|p| add(&p.id)),
            Target::AlarmPerson => alarm.person.into_iter().for_each(&mut add),
            Target::Backup => alarm.backup.into_iter().for_each(&mut add),
        }
    }
    if out.is_empty() {
        out = people.iter().map(|p| p.id.clone()).collect();
    }
    out
}

/// Where a notification rule sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// A push to the person's iPhone through Home Assistant.
    Phone,
    /// Every computer of theirs that's online: toast, popup or CODE RED by level.
    Desktop,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Phone => "phone",
            Channel::Desktop => "desktop",
        }
    }
    pub fn parse(s: &str) -> Option<Channel> {
        match s {
            "phone" => Some(Channel::Phone),
            "desktop" => Some(Channel::Desktop),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Channel::Phone => "Push my phone",
            Channel::Desktop => "Show on my computers",
        }
    }
}

/// One personal notification rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub level: Level,
    pub delay_minutes: i64,
    pub channel: Channel,
}

/// The rules a person starts with. They edit them on My rules.
pub fn default_rules() -> Vec<Rule> {
    use Channel::*;
    let r = |level, delay_minutes, channel| Rule {
        level,
        delay_minutes,
        channel,
    };
    vec![
        r(Level::Emergency, 0, Phone),
        r(Level::Emergency, 0, Desktop),
        r(Level::Emergency, 1, Phone),
        r(Level::Emergency, 3, Phone),
        r(Level::Critical, 0, Phone),
        r(Level::Critical, 0, Desktop),
        r(Level::Critical, 5, Phone),
        r(Level::Critical, 15, Phone),
        r(Level::High, 0, Phone),
        r(Level::High, 0, Desktop),
        r(Level::High, 30, Phone),
        r(Level::Low, 0, Desktop),
        r(Level::Low, 0, Phone),
    ]
}

pub const DEFAULT_POLICY: &str = "household";

/// The ready-made policies, created on first start (P8). Admins edit them
/// on the Escalation page.
pub fn builtin_policies() -> Vec<Policy> {
    let layer = |targets: Vec<Target>, after_minutes| Layer {
        targets,
        after_minutes,
    };
    let admin = || Target::Role {
        role: "admin".into(),
    };
    let policy = |slug: &str, name: &str, layers| Policy {
        slug: slug.into(),
        name: name.into(),
        layers,
    };
    vec![
        policy(
            DEFAULT_POLICY,
            "Household",
            vec![layer(vec![Target::Everyone], 0)],
        ),
        policy(
            "personal",
            "Person on the alarm",
            vec![layer(vec![Target::AlarmPerson], 0)],
        ),
        policy(
            "with-backup",
            "Person, then their backup",
            vec![
                layer(vec![Target::AlarmPerson], 30),
                layer(vec![Target::Backup], 0),
            ],
        ),
        policy("admin", "Admins", vec![layer(vec![admin()], 0)]),
        policy(
            "critical",
            "Admins, then everyone",
            vec![layer(vec![admin()], 10), layer(vec![Target::Everyone], 0)],
        ),
    ]
}

#[cfg(test)]
mod tests;
