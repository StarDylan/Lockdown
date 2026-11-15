//! Lockdown's place in Grafana's notification policy tree (P4, D55).
//!
//! One policy, near the top of the tree, sends every alert with a Lockdown
//! `severity` to the hub's one contact point. Who gets told and when is
//! decided on the hub's Escalation page, not in Grafana. Dylan can still
//! add mute timings (quiet hours) to it in Grafana; the hub only writes it
//! once.
//!
//! The tree is handled as raw JSON so fields the hub doesn't know about
//! (Dylan's own policies, newer Grafana fields) round-trip untouched.

use serde_json::{json, Value};

/// Today's labels (D63), and every older name so existing rules keep
/// working until they're edited.
pub const SEVERITY_REGEX: &str =
    "e|p-high|p-medium|p-low|high|medium|low|p1|p2|p3|emergency|critical|warning|notice|info";
pub const CONTACT_POINT_NAME: &str = "Lockdown";
pub const CONTACT_POINT_UID: &str = "lockdown";

/// The contact points the old chains made (`lockdown-<chain>`), removed
/// once the new policy is in place.
pub const OLD_CONTACT_POINTS: [&str; 8] = [
    "lockdown-everyone",
    "lockdown-person",
    "lockdown-backup",
    "lockdown-admin",
    "lockdown-home",
    "lockdown-desk-first",
    "lockdown-home-wait",
    "lockdown-awake",
];

/// Is this the hub's policy (old or new)?
pub fn is_lockdown_policy(policy: &Value) -> bool {
    policy
        .get("object_matchers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_array)
        .any(|m| {
            m.first().and_then(Value::as_str) == Some("severity")
                && m.get(1).and_then(Value::as_str) == Some("=~")
                && m.get(2)
                    .and_then(Value::as_str)
                    .is_some_and(|v| v.contains("emergency") || v.contains("p1"))
        })
}

/// The hub's policy. Every alarm is its own group, sent straight away;
/// Grafana's repeats are ignored by the hub, so they're kept rare.
pub fn lockdown_policy() -> Value {
    json!({
        "receiver": CONTACT_POINT_NAME,
        "object_matchers": [["severity", "=~", SEVERITY_REGEX]],
        "group_by": ["..."],
        "group_wait": "0s",
        "group_interval": "1m",
        "repeat_interval": "4h",
    })
}

/// Brings an existing Lockdown policy's `severity` matcher up to date with
/// today's level names, leaving the rest of it (timings, grouping, child
/// policies) as Dylan has it. A deleted policy stays deleted. Returns
/// whether the tree changed.
pub fn refresh_severity_matcher(root: &mut Value) -> bool {
    let Some(policy) = root
        .get_mut("routes")
        .and_then(Value::as_array_mut)
        .and_then(|l| l.iter_mut().find(|p| is_lockdown_policy(p)))
    else {
        return false;
    };
    let mut changed = false;
    for m in policy["object_matchers"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        if m[0] == "severity" && m[1] == "=~" && m[2] != SEVERITY_REGEX {
            m[2] = json!(SEVERITY_REGEX);
            changed = true;
        }
    }
    changed
}

/// Puts the hub's policy first in the root's policies. An old Lockdown
/// subtree (route and step policies) is replaced, keeping any mute or
/// active timings Dylan set on it. Returns whether the tree changed.
pub fn put_lockdown_policy(root: &mut Value) -> bool {
    let Some(obj) = root.as_object_mut() else {
        return false;
    };
    let routes = obj.entry("routes").or_insert_with(|| json!([]));
    if !routes.is_array() {
        *routes = json!([]);
    }
    let list = routes.as_array_mut().unwrap();
    let mut new = lockdown_policy();
    match list.iter().position(is_lockdown_policy) {
        Some(i) => {
            for key in ["mute_time_intervals", "active_time_intervals"] {
                if let Some(v) = list[i].get(key) {
                    new[key] = v.clone();
                }
            }
            if list[i] == new {
                return false;
            }
            list[i] = new;
        }
        None => list.insert(0, new),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_the_old_subtree_and_keeps_quiet_hours() {
        let mut root = json!({
            "receiver": "email",
            "routes": [
                {"receiver": "email", "object_matchers": [["team", "=", "infra"]]},
                {
                    "receiver": "Lockdown: Everyone",
                    "object_matchers": [["severity", "=~", "info|notice|warning|critical|emergency"]],
                    "mute_time_intervals": ["nights"],
                    "routes": [{"object_matchers": [["route", "=", "home"]]}],
                },
            ],
        });
        assert!(put_lockdown_policy(&mut root));
        let routes = root["routes"].as_array().unwrap();
        assert_eq!(routes.len(), 2);
        // Dylan's own policy stays where it was.
        assert_eq!(routes[0]["object_matchers"][0][0], "team");
        assert_eq!(routes[1]["receiver"], CONTACT_POINT_NAME);
        assert_eq!(routes[1]["mute_time_intervals"], json!(["nights"]));
        assert!(routes[1].get("routes").is_none());
        // Putting it again changes nothing.
        assert!(!put_lockdown_policy(&mut root));
    }

    #[test]
    fn refreshing_the_matcher_keeps_the_rest_and_respects_deletion() {
        let mut root = json!({"receiver": "email", "routes": [{
            "receiver": CONTACT_POINT_NAME,
            "object_matchers": [["severity", "=~", "e|p1|p2|p3|emergency"]],
            "mute_time_intervals": ["nights"],
            "group_interval": "5m",
        }]});
        assert!(refresh_severity_matcher(&mut root));
        let p = &root["routes"][0];
        assert_eq!(p["object_matchers"][0][2], SEVERITY_REGEX);
        assert_eq!(p["mute_time_intervals"], json!(["nights"]));
        assert_eq!(p["group_interval"], "5m");
        assert!(!refresh_severity_matcher(&mut root));
        // Dylan deleted the policy: it isn't put back.
        let mut gone = json!({"receiver": "email", "routes": []});
        assert!(!refresh_severity_matcher(&mut gone));
        assert_eq!(gone["routes"], json!([]));
    }

    #[test]
    fn adds_the_policy_first_when_missing() {
        let mut root = json!({"receiver": "email"});
        assert!(put_lockdown_policy(&mut root));
        assert!(is_lockdown_policy(&root["routes"][0]));
    }
}
