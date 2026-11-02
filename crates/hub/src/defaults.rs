//! Ready-made chains and routes created on first start (P8,
//! `docs/routing.md`). After that, chains are edited in the hub and routes
//! in Grafana's policy editor. The route definitions here are also the
//! fallback when Grafana's policy tree can't be read.

use crate::quiet::StepQuiet;
use crate::routing::{Audience, Chain, Channel, Filter, IfNobody, Target};
use crate::time::{Millis, MINUTE};

fn t(audience: Audience, filter: Filter, channel: Channel) -> Target {
    Target {
        audience,
        filter,
        channel,
    }
}

pub fn builtin_chains() -> Vec<Chain> {
    use Audience::*;
    use Channel::*;
    use Filter as F;
    let chain = |slug: &str, name: &str, targets: Vec<Target>, if_nobody| Chain {
        slug: slug.into(),
        name: name.into(),
        targets,
        if_nobody,
    };
    vec![
        chain(
            "everyone",
            "Everyone",
            vec![t(Everyone, F::None, AllDevices)],
            IfNobody::Skip,
        ),
        chain(
            "person",
            "Person on the alarm",
            vec![t(AlarmPerson, F::None, WhereYouAre)],
            IfNobody::Everyone,
        ),
        chain(
            "backup",
            "Their backup",
            vec![t(Backup, F::None, WhereYouAre)],
            IfNobody::Everyone,
        ),
        chain(
            "admin",
            "Admin",
            vec![t(
                Role {
                    role: "admin".into(),
                },
                F::None,
                WhereYouAre,
            )],
            IfNobody::Everyone,
        ),
        chain(
            "home",
            "Whoever's home",
            vec![
                t(Everyone, F::Home, AllDevices),
                t(Everyone, F::None, Phone),
            ],
            IfNobody::Skip,
        ),
        chain(
            "desk-first",
            "At a computer, else phones at home",
            vec![
                t(Everyone, F::AtComputer, Desktop),
                t(Everyone, F::Home, Phone),
                t(Everyone, F::None, Phone),
            ],
            IfNobody::Wait,
        ),
        chain(
            "home-wait",
            "Someone home, when they get there",
            vec![t(Everyone, F::Home, Phone)],
            IfNobody::Wait,
        ),
        chain(
            "awake",
            "Whoever's awake, else everyone",
            vec![
                t(Everyone, F::Awake, AllDevices),
                t(Everyone, F::None, AllDevices),
            ],
            IfNobody::Skip,
        ),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepDef {
    pub chain_slug: String,
    /// Delay from the alarm firing (Grafana's group wait for the step).
    pub delay: Millis,
    /// How often people notified by this step get repeats until they ack.
    pub repeat: Millis,
    /// Quiet hours from the step's policy (P22).
    pub quiet: StepQuiet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteDef {
    pub name: String,
    pub steps: Vec<StepDef>,
}

/// Hub-side extras for the ready-made routes: (route, step that raises, level).
pub const BUILTIN_RAISES: &[(&str, usize, u8)] = &[("critical", 3, 4)];

pub fn builtin_routes() -> Vec<RouteDef> {
    let step = |chain: &str, delay_min: i64, repeat_min: i64| StepDef {
        chain_slug: chain.into(),
        delay: delay_min * MINUTE,
        repeat: repeat_min * MINUTE,
        quiet: StepQuiet::default(),
    };
    let route = |name: &str, steps| RouteDef {
        name: name.into(),
        steps,
    };
    vec![
        route("household", vec![step("everyone", 0, 60)]),
        route("personal", vec![step("person", 0, 15)]),
        route(
            "with-backup",
            vec![step("person", 0, 15), step("backup", 30, 15)],
        ),
        route("admin", vec![step("admin", 0, 60)]),
        route("home", vec![step("home", 0, 30)]),
        route("desk-first", vec![step("desk-first", 0, 60)]),
        route("home-wait", vec![step("home-wait", 0, 60)]),
        route(
            "critical",
            vec![
                step("admin", 0, 2),
                step("home", 10, 2),
                step("everyone", 20, 1),
            ],
        ),
    ]
}

pub const DEFAULT_ROUTE: &str = "household";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_route_step_uses_a_builtin_chain() {
        let chains: Vec<_> = builtin_chains().into_iter().map(|c| c.slug).collect();
        for r in builtin_routes() {
            for s in &r.steps {
                assert!(
                    chains.contains(&s.chain_slug),
                    "{} uses {}",
                    r.name,
                    s.chain_slug
                );
            }
        }
        assert!(builtin_routes().iter().any(|r| r.name == DEFAULT_ROUTE));
    }
}
