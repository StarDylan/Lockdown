//! Grafana's notification policy tree (P4, P6).
//!
//! The hub owns one subtree: a "Lockdown" policy matching the `severity`
//! label, with a child policy per route and, under each route, one child
//! per step (sibling policies with "continue matching"). The hub creates
//! it on first start; after that Dylan edits it in Grafana and the hub
//! only reads it.
//!
//! The tree is handled as raw JSON so fields the hub doesn't know about
//! (Dylan's own policies, newer Grafana fields) round-trip untouched.

use crate::defaults::{RouteDef, StepDef};
use crate::quiet::StepQuiet;
use crate::routing::Chain;
use crate::time::{format_duration, parse_duration, Millis};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

pub const SEVERITY_REGEX: &str = "info|notice|warning|critical|emergency";

pub fn contact_point_name(chain: &Chain) -> String {
    format!("Lockdown: {}", chain.name)
}

pub fn contact_point_uid(slug: &str) -> String {
    format!("lockdown-{slug}")
}

fn matchers(policy: &Value) -> Vec<(String, String, String)> {
    policy
        .get("object_matchers")
        .and_then(Value::as_array)
        .map(|ms| {
            ms.iter()
                .filter_map(|m| {
                    let m = m.as_array()?;
                    Some((
                        m.first()?.as_str()?.to_string(),
                        m.get(1)?.as_str()?.to_string(),
                        m.get(2)?.as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Is this the hub's top-level policy?
pub fn is_lockdown_policy(policy: &Value) -> bool {
    matchers(policy)
        .iter()
        .any(|(name, op, value)| name == "severity" && op == "=~" && value.contains("emergency"))
}

pub fn find_lockdown_policy(root: &Value) -> Option<&Value> {
    root.get("routes")?
        .as_array()?
        .iter()
        .find(|p| is_lockdown_policy(p))
}

/// The route a policy is for, from its `route` matcher. `route=~"|household"`
/// (household also catches alarms with no route label) gives `household`.
fn route_name(policy: &Value) -> Option<String> {
    matchers(policy).into_iter().find_map(|(name, op, value)| {
        if name != "route" {
            return None;
        }
        match op.as_str() {
            "=" => Some(value),
            "=~" => value
                .split('|')
                .map(str::trim)
                .find(|v| !v.is_empty())
                .map(str::to_string),
            _ => None,
        }
    })
}

#[derive(Clone)]
struct Timing {
    group_wait: Millis,
    repeat: Millis,
    quiet: StepQuiet,
}

/// A policy's list of time interval names, if it sets one.
fn names(policy: &Value, key: &str) -> Option<Vec<String>> {
    policy.get(key).and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    })
}

/// Timing settings, each inherited from the parent unless the policy sets
/// it. Mute and active timings are inherited the same way: a child that
/// sets its own list replaces the parent's.
fn timing(policy: &Value, inherited: &Timing) -> Timing {
    let get = |key: &str| {
        policy
            .get(key)
            .and_then(Value::as_str)
            .and_then(parse_duration)
            .map(|d| d.as_millis() as Millis)
    };
    Timing {
        group_wait: get("group_wait").unwrap_or(inherited.group_wait),
        repeat: get("repeat_interval").unwrap_or(inherited.repeat),
        quiet: StepQuiet {
            mute: names(policy, "mute_time_intervals").unwrap_or(inherited.quiet.mute.clone()),
            active: names(policy, "active_time_intervals")
                .unwrap_or(inherited.quiet.active.clone()),
        },
    }
}

/// Reads the routes out of Grafana's policy tree. `receivers` maps contact
/// point names to chain slugs; steps whose contact point isn't a hub chain
/// are left out.
pub fn parse_routes(root: &Value, receivers: &HashMap<String, String>) -> Vec<RouteDef> {
    // Alertmanager defaults.
    let defaults = Timing {
        group_wait: 30_000,
        repeat: 4 * 3_600_000,
        quiet: StepQuiet::default(),
    };
    let root_timing = timing(root, &defaults);
    let Some(parent) = find_lockdown_policy(root) else {
        return vec![];
    };
    let parent_timing = timing(parent, &root_timing);
    let parent_receiver = parent.get("receiver").and_then(Value::as_str);

    let mut out = vec![];
    for route in parent
        .get("routes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(name) = route_name(route) else {
            continue;
        };
        let route_timing = timing(route, &parent_timing);
        let route_receiver = route
            .get("receiver")
            .and_then(Value::as_str)
            .or(parent_receiver);
        let children: Vec<&Value> = route
            .get("routes")
            .and_then(Value::as_array)
            .map(|v| v.iter().collect())
            .unwrap_or_default();
        let mut steps = vec![];
        let step_policies: Vec<&Value> = if children.is_empty() {
            vec![route]
        } else {
            children
        };
        for step in step_policies {
            let t = timing(step, &route_timing);
            let receiver = step
                .get("receiver")
                .and_then(Value::as_str)
                .or(route_receiver);
            let Some(slug) = receiver.and_then(|r| receivers.get(r)) else {
                continue;
            };
            steps.push(StepDef {
                chain_slug: slug.clone(),
                delay: t.group_wait,
                repeat: t.repeat,
                quiet: t.quiet,
            });
        }
        steps.sort_by_key(|s| s.delay);
        if !steps.is_empty() {
            out.push(RouteDef { name, steps });
        }
    }
    out
}

fn dur(ms: Millis) -> String {
    format_duration(Duration::from_millis(ms.max(0) as u64))
}

/// The hub's subtree for the ready-made routes.
pub fn build_lockdown_policy(routes: &[RouteDef], chains: &[Chain]) -> Value {
    let cp = |slug: &str| {
        chains
            .iter()
            .find(|c| c.slug == slug)
            .map(contact_point_name)
            .unwrap_or_else(|| format!("Lockdown: {slug}"))
    };
    let route_policies: Vec<Value> = routes
        .iter()
        .map(|r| {
            let matcher = if r.name == crate::defaults::DEFAULT_ROUTE {
                json!(["route", "=~", format!("|{}", r.name)])
            } else {
                json!(["route", "=", r.name])
            };
            let steps: Vec<Value> = r
                .steps
                .iter()
                .map(|s| {
                    json!({
                        "receiver": cp(&s.chain_slug),
                        "group_wait": dur(s.delay),
                        "repeat_interval": dur(s.repeat),
                        "continue": true,
                    })
                })
                .collect();
            json!({
                "receiver": cp(&r.steps[0].chain_slug),
                "object_matchers": [matcher],
                "routes": steps,
            })
        })
        .collect();
    json!({
        "receiver": cp("everyone"),
        "object_matchers": [["severity", "=~", SEVERITY_REGEX]],
        // Every alarm is its own group.
        "group_by": ["..."],
        "group_wait": "0s",
        "group_interval": "1m",
        "repeat_interval": "1h",
        "routes": route_policies,
    })
}

/// Adds the hub's subtree to the front of the root's policies, unless it's
/// already there. Returns whether the tree changed.
pub fn insert_lockdown_policy(root: &mut Value, lockdown: Value) -> bool {
    if find_lockdown_policy(root).is_some() {
        return false;
    }
    let Some(obj) = root.as_object_mut() else {
        return false;
    };
    let routes = obj.entry("routes").or_insert_with(|| json!([]));
    if !routes.is_array() {
        *routes = json!([]);
    }
    routes.as_array_mut().unwrap().insert(0, lockdown);
    true
}

#[cfg(test)]
mod tests;
