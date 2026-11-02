//! Target chains and the safety rules (`docs/routing.md`).
//!
//! [`resolve`] is a pure function: given who exists, where they are and
//! the alarm, it says which phones and computers a chain reaches right now.
//! The safety rules are applied here, after the chain, so no chain can
//! weaken them.

use lockdown_protocol::Level;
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

/// What the hub knows about a person's whereabouts. `None` is unknown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub home: Option<bool>,
    pub awake: Option<bool>,
    pub in_meeting: Option<bool>,
    pub mic_active: Option<bool>,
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
    /// Not in a meeting by calendar, and not on a call by mic. Unknown is free.
    pub fn is_free(&self) -> bool {
        !(self.in_meeting.unwrap_or(false) || self.mic_active.unwrap_or(false))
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
    /// Safety rule 1: Level 4 reaches everyone on every device.
    EmergencyEveryone,
    /// Safety rule 2: Level 3+ never waits and is never skipped.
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
    // Safety rule 1: Level 4 reaches everyone on every device, whatever the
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
        // Safety rule 2: Level 3 and up never wait and are never skipped.
        _ if alarm.level >= Level::Critical => {
            finish(everyone_phones(people), Outcome::CriticalNeverWaits)
        }
        IfNobody::Wait => finish(vec![], Outcome::Waiting),
        IfNobody::Skip => finish(vec![], Outcome::Skipped),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defaults::builtin_chains;

    fn chain(slug: &str) -> Chain {
        builtin_chains()
            .into_iter()
            .find(|c| c.slug == slug)
            .unwrap()
    }

    fn person(id: &str) -> PersonCtx {
        PersonCtx {
            id: id.into(),
            roles: vec!["member".into()],
            has_phone: true,
            presence: Presence {
                home: Some(true),
                awake: Some(true),
                in_meeting: Some(false),
                mic_active: Some(false),
            },
            devices: vec![],
        }
    }

    fn with_computer(mut p: PersonCtx, online: bool, in_use: bool) -> PersonCtx {
        p.devices.push(DeviceCtx {
            id: format!("{}-pc", p.id),
            online,
            in_use,
        });
        p
    }

    fn household() -> Vec<PersonCtx> {
        let mut dylan = with_computer(person("dylan"), true, true);
        dylan.roles.push("admin".into());
        let sam = with_computer(person("sam"), true, false);
        vec![dylan, sam]
    }

    fn alarm(level: Level) -> AlarmCtx {
        AlarmCtx {
            level,
            person: None,
            backup: None,
        }
    }

    fn phone(p: &str) -> Endpoint {
        Endpoint::Phone { person: p.into() }
    }
    fn desk(p: &str) -> Endpoint {
        Endpoint::Desktop {
            person: p.into(),
            device: format!("{p}-pc"),
        }
    }

    #[test]
    fn everyone_reaches_every_device() {
        let r = resolve(&chain("everyone"), &alarm(Level::Warning), &household());
        assert_eq!(
            r.endpoints,
            vec![desk("dylan"), desk("sam"), phone("dylan"), phone("sam")]
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn person_on_the_alarm_where_you_are() {
        // Story 2: Dylan is at the Mac, so only the Mac gets it.
        let mut a = alarm(Level::Warning);
        a.person = Some("dylan".into());
        let r = resolve(&chain("person"), &a, &household());
        assert_eq!(r.endpoints, vec![desk("dylan")]);

        // Sam isn't at the PC, so Sam's phone.
        a.person = Some("sam".into());
        let r = resolve(&chain("person"), &a, &household());
        assert_eq!(r.endpoints, vec![phone("sam")]);
    }

    #[test]
    fn personal_alarm_without_person_falls_to_everyones_phones() {
        let r = resolve(&chain("person"), &alarm(Level::Notice), &household());
        assert_eq!(r.outcome, Outcome::IfNobodyEveryone);
        assert_eq!(r.endpoints, vec![phone("dylan"), phone("sam")]);
    }

    #[test]
    fn desk_first_uses_computers_then_phones_at_home_then_waits() {
        // Story 3, 10:02 AM: only Dylan is at a computer.
        let people = household();
        let r = resolve(&chain("desk-first"), &alarm(Level::Notice), &people);
        assert_eq!(r.endpoints, vec![desk("dylan")]);

        // 10:17 AM: nobody at a computer, so phones at home.
        let idle: Vec<_> = people
            .into_iter()
            .map(|mut p| {
                p.devices.iter_mut().for_each(|d| d.in_use = false);
                p
            })
            .collect();
        let r = resolve(&chain("desk-first"), &alarm(Level::Notice), &idle);
        assert_eq!(r.outcome, Outcome::Target { index: 1 });
        assert_eq!(r.endpoints, vec![phone("dylan"), phone("sam")]);
    }

    #[test]
    fn whoevers_home_skips_people_away() {
        // Story 5: Dylan is away, Sam is home.
        let mut people = household();
        people[0].presence.home = Some(false);
        let r = resolve(&chain("home"), &alarm(Level::Warning), &people);
        assert_eq!(r.people(), vec!["sam".to_string()]);
    }

    #[test]
    fn home_wait_waits_when_nobody_is_home() {
        // Story 4.
        let mut people = household();
        people
            .iter_mut()
            .for_each(|p| p.presence.home = Some(false));
        let r = resolve(&chain("home-wait"), &alarm(Level::Notice), &people);
        assert_eq!(r.outcome, Outcome::Waiting);
        assert!(r.endpoints.is_empty());
    }

    // ---- Safety rules (docs/routing.md § Safety rules) ----

    #[test]
    fn safety_1_level_4_reaches_everyone_on_every_device_whatever_the_chain() {
        let narrow = Chain {
            slug: "narrow".into(),
            name: "Narrow".into(),
            targets: vec![Target {
                audience: Audience::Person { id: "dylan".into() },
                filter: Filter::AtComputer,
                channel: Channel::Desktop,
            }],
            if_nobody: IfNobody::Skip,
        };
        let mut people = household();
        // Sam is asleep, away and in a meeting: none of it matters.
        people[1].presence = Presence {
            home: Some(false),
            awake: Some(false),
            in_meeting: Some(true),
            mic_active: Some(true),
        };
        for c in [narrow, chain("home-wait"), chain("person")] {
            let r = resolve(&c, &alarm(Level::Emergency), &people);
            assert_eq!(r.outcome, Outcome::EmergencyEveryone, "{}", c.slug);
            assert_eq!(r.endpoints.len(), 4, "{}", c.slug);
        }
    }

    #[test]
    fn safety_1_level_4_with_no_targets_at_all() {
        let empty = Chain {
            slug: "empty".into(),
            name: "Empty".into(),
            targets: vec![],
            if_nobody: IfNobody::Wait,
        };
        let r = resolve(&empty, &alarm(Level::Emergency), &household());
        assert_eq!(r.endpoints.len(), 4);
    }

    #[test]
    fn safety_2_level_3_never_waits_or_skips() {
        let mut people = household();
        people
            .iter_mut()
            .for_each(|p| p.presence.home = Some(false));
        for c in [chain("home-wait"), {
            let mut c = chain("home-wait");
            c.if_nobody = IfNobody::Skip;
            c
        }] {
            let r = resolve(&c, &alarm(Level::Critical), &people);
            assert_eq!(r.outcome, Outcome::CriticalNeverWaits);
            assert_eq!(r.endpoints, vec![phone("dylan"), phone("sam")]);
        }
        // Below Level 3 the chain may wait.
        let r = resolve(&chain("home-wait"), &alarm(Level::Warning), &people);
        assert_eq!(r.outcome, Outcome::Waiting);
    }

    #[test]
    fn safety_2_person_without_phone_still_reached_by_computer() {
        let mut people = household();
        people[1].has_phone = false;
        people
            .iter_mut()
            .for_each(|p| p.presence.home = Some(false));
        let r = resolve(&chain("home-wait"), &alarm(Level::Critical), &people);
        assert!(r.endpoints.contains(&desk("sam")));
    }

    #[test]
    fn safety_3_unknown_home_counts_as_home() {
        let mut people = household();
        people.iter_mut().for_each(|p| p.presence.home = None);
        let r = resolve(&chain("home-wait"), &alarm(Level::Notice), &people);
        assert_eq!(r.people(), vec!["dylan".to_string(), "sam".to_string()]);
    }

    #[test]
    fn safety_3_offline_agent_is_not_in_use_and_falls_to_phone() {
        let mut a = alarm(Level::Warning);
        a.person = Some("dylan".into());
        let people = vec![with_computer(person("dylan"), false, true)];
        let r = resolve(&chain("person"), &a, &people);
        assert_eq!(r.endpoints, vec![phone("dylan")]);
    }

    #[test]
    fn safety_3_unknown_awake_and_free_count_as_awake_and_free() {
        let mut p = person("dylan");
        p.presence = Presence::default();
        assert!(p.presence.is_awake());
        assert!(p.presence.is_free());
        assert!(p.presence.is_home());
        assert!(!p.presence.is_away());
    }

    #[test]
    fn chains_round_trip_as_json() {
        for c in builtin_chains() {
            let j = serde_json::to_string(&c.targets).unwrap();
            let back: Vec<Target> = serde_json::from_str(&j).unwrap();
            assert_eq!(back, c.targets);
        }
    }
}
