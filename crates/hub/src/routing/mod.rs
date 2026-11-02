//! Target chains and the safety rules (`docs/routing.md`).
//!
//! [`resolve`] is a pure function: given who exists, where they are and
//! the alarm, it says which phones and computers a chain reaches right now.
//! The safety rules are applied here, after the chain, so no chain can
//! weaken them.

use lockdown_protocol::Level;
use serde::{Deserialize, Serialize};

mod chain;
pub use chain::{Audience, Chain, Channel, Filter, IfNobody, Target};

/// What the hub knows about a person's whereabouts. `None` is unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub home: Option<bool>,
    pub awake: Option<bool>,
    pub in_meeting: Option<bool>,
}

impl Presence {
    /// Safety rule 3: unknown home counts as home.
    pub fn is_home(&self) -> bool {
        self.home.unwrap_or(true)
    }
    pub fn is_away(&self) -> bool {
        self.home == Some(false)
    }
    /// Unknown counts as awake (the noisier answer).
    pub fn is_awake(&self) -> bool {
        self.awake.unwrap_or(true)
    }
    /// Not in a meeting, by the person's HA meeting entity. Unknown is free.
    pub fn is_free(&self) -> bool {
        !self.in_meeting.unwrap_or(false)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCtx {
    pub id: String,
    /// The agent is connected. An offline agent can't be reached and
    /// doesn't count as in use (safety rule 3).
    pub online: bool,
    pub in_use: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonCtx {
    pub id: String,
    pub roles: Vec<String>,
    pub has_phone: bool,
    pub presence: Presence,
    pub devices: Vec<DeviceCtx>,
}

impl PersonCtx {
    fn online_devices(&self) -> impl Iterator<Item = &DeviceCtx> {
        self.devices.iter().filter(|d| d.online)
    }
    pub fn at_computer(&self) -> bool {
        self.online_devices().any(|d| d.in_use)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlarmCtx {
    pub level: Level,
    pub person: Option<String>,
    pub backup: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(tag = "channel", rename_all = "snake_case")]
pub enum Endpoint {
    Phone { person: String },
    Desktop { person: String, device: String },
}

impl Endpoint {
    pub fn person(&self) -> &str {
        match self {
            Endpoint::Phone { person } | Endpoint::Desktop { person, .. } => person,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    /// Target number `index` (0-based) was the first to match anyone.
    Target {
        index: usize,
    },
    /// Nobody matched and the chain says "everyone".
    IfNobodyEveryone,
    Waiting,
    Skipped,
    /// Safety rule 1: Level 5 reaches everyone on every device.
    EmergencyEveryone,
    /// Safety rule 2: Level 4+ never waits and is never skipped.
    CriticalNeverWaits,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Resolution {
    pub endpoints: Vec<Endpoint>,
    pub outcome: Outcome,
}

impl Resolution {
    pub fn people(&self) -> Vec<String> {
        let mut p: Vec<String> = self
            .endpoints
            .iter()
            .map(|e| e.person().to_string())
            .collect();
        p.dedup();
        p
    }
}

fn audience_matches(a: &Audience, p: &PersonCtx, alarm: &AlarmCtx) -> bool {
    match a {
        Audience::Person { id } => &p.id == id,
        Audience::AlarmPerson => alarm.person.as_deref() == Some(p.id.as_str()),
        Audience::Backup => alarm.backup.as_deref() == Some(p.id.as_str()),
        Audience::Role { role } => p.roles.iter().any(|r| r == role),
        Audience::Everyone => true,
    }
}

fn filter_matches(f: Filter, p: &PersonCtx) -> bool {
    match f {
        Filter::None => true,
        Filter::Home => p.presence.is_home(),
        Filter::Away => p.presence.is_away(),
        Filter::AtComputer => p.at_computer(),
        Filter::Awake => p.presence.is_awake(),
        Filter::Free => p.presence.is_free(),
    }
}

fn channel_endpoints(c: Channel, p: &PersonCtx) -> Vec<Endpoint> {
    let phone = || {
        p.has_phone.then(|| Endpoint::Phone {
            person: p.id.clone(),
        })
    };
    let desktop = |only_in_use: bool| -> Vec<Endpoint> {
        p.online_devices()
            .filter(|d| !only_in_use || d.in_use)
            .map(|d| Endpoint::Desktop {
                person: p.id.clone(),
                device: d.id.clone(),
            })
            .collect()
    };
    match c {
        Channel::Phone => phone().into_iter().collect(),
        Channel::Desktop => desktop(false),
        Channel::AllDevices => phone().into_iter().chain(desktop(false)).collect(),
        Channel::WhereYouAre => {
            let using = desktop(true);
            if using.is_empty() {
                phone().into_iter().collect()
            } else {
                using
            }
        }
    }
}

fn everyone(people: &[PersonCtx], channel: Channel) -> Vec<Endpoint> {
    people
        .iter()
        .flat_map(|p| channel_endpoints(channel, p))
        .collect()
}

/// Everyone's phones; people without a phone get their computers instead,
/// so nobody reachable is left out.
fn everyone_phones(people: &[PersonCtx]) -> Vec<Endpoint> {
    people
        .iter()
        .flat_map(|p| {
            let phones = channel_endpoints(Channel::Phone, p);
            if phones.is_empty() {
                channel_endpoints(Channel::Desktop, p)
            } else {
                phones
            }
        })
        .collect()
}

fn finish(mut endpoints: Vec<Endpoint>, outcome: Outcome) -> Resolution {
    endpoints.sort();
    endpoints.dedup();
    Resolution { endpoints, outcome }
}

/// Works out who a chain reaches right now, then applies the safety rules.
pub fn resolve(chain: &Chain, alarm: &AlarmCtx, people: &[PersonCtx]) -> Resolution {
    // Safety rule 1: Level 5 reaches everyone on every device, whatever the
    // chain says. Wait, skip, filters and channels don't apply.
    if alarm.level >= Level::Emergency {
        return finish(
            everyone(people, Channel::AllDevices),
            Outcome::EmergencyEveryone,
        );
    }

    for (index, target) in chain.targets.iter().enumerate() {
        let endpoints: Vec<Endpoint> = people
            .iter()
            .filter(|p| audience_matches(&target.audience, p, alarm))
            .filter(|p| filter_matches(target.filter, p))
            .flat_map(|p| channel_endpoints(target.channel, p))
            .collect();
        if !endpoints.is_empty() {
            return finish(endpoints, Outcome::Target { index });
        }
    }

    match chain.if_nobody {
        IfNobody::Everyone => finish(everyone_phones(people), Outcome::IfNobodyEveryone),
        // Safety rule 2: Level 4 and up never wait and are never skipped.
        _ if alarm.level >= Level::Critical => {
            finish(everyone_phones(people), Outcome::CriticalNeverWaits)
        }
        IfNobody::Wait => finish(vec![], Outcome::Waiting),
        IfNobody::Skip => finish(vec![], Outcome::Skipped),
    }
}

#[cfg(test)]
mod tests;
