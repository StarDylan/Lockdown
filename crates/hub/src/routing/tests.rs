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
