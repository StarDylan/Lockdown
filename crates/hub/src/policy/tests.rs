use super::*;
use crate::defaults::{builtin_chains, builtin_routes};

fn receivers() -> HashMap<String, String> {
    builtin_chains()
        .iter()
        .map(|c| (contact_point_name(c), c.slug.clone()))
        .collect()
}

#[test]
fn built_tree_parses_back_to_the_same_routes() {
    let chains = builtin_chains();
    let routes = builtin_routes();
    let mut root = json!({
        "receiver": "email",
        "group_by": ["grafana_folder", "alertname"],
        "routes": [{"receiver": "email", "object_matchers": [["team", "=", "infra"]]}],
    });
    assert!(insert_lockdown_policy(
        &mut root,
        build_lockdown_policy(&routes, &chains)
    ));
    // Inserting again is a no-op.
    assert!(!insert_lockdown_policy(
        &mut root,
        build_lockdown_policy(&routes, &chains)
    ));
    // Dylan's own policy is kept, after ours.
    assert_eq!(root["routes"].as_array().unwrap().len(), 2);
    assert_eq!(root["routes"][1]["object_matchers"][0][0], "team");

    let parsed = parse_routes(&root, &receivers());
    assert_eq!(parsed, routes);
}

#[test]
fn steps_inherit_timing_and_ignore_foreign_contact_points() {
    let root = json!({
        "receiver": "email",
        "routes": [{
            "receiver": "Lockdown: Everyone",
            "object_matchers": [["severity", "=~", SEVERITY_REGEX]],
            "group_wait": "0s",
            "repeat_interval": "1h",
            "routes": [
                {"object_matchers": [["route", "=", "garage"]], "receiver": "Lockdown: Whoever's home"},
                {"object_matchers": [["route", "=", "mixed"]], "routes": [
                    {"receiver": "email", "group_wait": "1m"},
                    {"receiver": "Lockdown: Admin", "group_wait": "5m", "repeat_interval": "10m"},
                ]},
            ],
        }],
    });
    let parsed = parse_routes(&root, &receivers());
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].name, "garage");
    assert_eq!(
        parsed[0].steps,
        vec![StepDef {
            chain_slug: "home".into(),
            delay: 0,
            repeat: 3_600_000,
            quiet: Default::default(),
        }]
    );
    assert_eq!(
        parsed[1].steps,
        vec![StepDef {
            chain_slug: "admin".into(),
            delay: 300_000,
            repeat: 600_000,
            quiet: Default::default(),
        }]
    );
}

#[test]
fn no_lockdown_policy_means_no_routes() {
    let root = json!({"receiver": "email", "routes": []});
    assert!(parse_routes(&root, &receivers()).is_empty());
}

#[test]
fn steps_inherit_quiet_hours_unless_they_set_their_own() {
    let root = json!({
        "routes": [{
            "receiver": "Lockdown: Everyone",
            "object_matchers": [["severity", "=~", SEVERITY_REGEX]],
            "routes": [{
                "object_matchers": [["route", "=", "with-backup"]],
                "mute_time_intervals": ["nights"],
                "routes": [
                    {"receiver": "Lockdown: Person on the alarm"},
                    {"receiver": "Lockdown: Their backup", "group_wait": "30m",
                     "mute_time_intervals": [], "active_time_intervals": ["office"]},
                ],
            }],
        }],
    });
    let parsed = parse_routes(&root, &receivers());
    let steps = &parsed[0].steps;
    assert_eq!(steps[0].quiet.mute, vec!["nights".to_string()]);
    assert!(steps[0].quiet.active.is_empty());
    assert!(steps[1].quiet.mute.is_empty(), "an empty list clears it");
    assert_eq!(steps[1].quiet.active, vec!["office".to_string()]);
}
