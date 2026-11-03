//! Reading the escalation policy form.

use crate::escalation::{Layer, Policy, Target};

/// Reads the form: `name`, `slug` (new only), `n` layers, and for layer
/// `i` its ticked `t<i>` targets and `wait<i>` minutes. `op` is `save`,
/// `add` or `remove-<i>`.
pub fn parse(slug: &str, form: &[(String, String)]) -> (Policy, String) {
    let get = |k: &str| {
        form.iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_default()
    };
    let n: usize = get("n").parse().unwrap_or(0).min(20);
    let mut layers: Vec<Layer> = (0..n)
        .map(|i| Layer {
            targets: form
                .iter()
                .filter(|(k, _)| *k == format!("t{i}"))
                .filter_map(|(_, v)| Target::parse(v))
                .collect(),
            after_minutes: get(&format!("wait{i}"))
                .parse()
                .unwrap_or(0)
                .clamp(0, 24 * 60),
        })
        .collect();
    let op = get("op");
    if op == "add" {
        layers.push(Layer {
            targets: vec![Target::Everyone],
            after_minutes: 0,
        });
    } else if let Some(i) = op
        .strip_prefix("remove-")
        .and_then(|i| i.parse::<usize>().ok())
    {
        if i < layers.len() && layers.len() > 1 {
            layers.remove(i);
        }
    }
    let slug = if slug.is_empty() {
        slugify(&get("slug"))
    } else {
        slug.to_string()
    };
    let policy = Policy {
        slug,
        name: get("name"),
        layers,
    };
    (policy, op)
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn reads_layers_and_ops() {
        let f = form(&[
            ("name", "Night shift"),
            ("slug", "Night Shift!"),
            ("n", "2"),
            ("t0", "role:admin"),
            ("wait0", "10"),
            ("t1", "everyone"),
            ("t1", "$person"),
            ("wait1", "0"),
            ("op", "save"),
        ]);
        let (p, op) = parse("", &f);
        assert_eq!(op, "save");
        assert_eq!(p.slug, "night-shift");
        assert_eq!(p.layers.len(), 2);
        assert_eq!(p.layers[0].after_minutes, 10);
        assert_eq!(p.layers[1].targets, [Target::Everyone, Target::AlarmPerson]);

        let mut f2 = f.clone();
        f2.retain(|(k, _)| k != "op");
        f2.push(("op".into(), "remove-0".into()));
        let (p, _) = parse("night-shift", &f2);
        assert_eq!(p.layers.len(), 1);
        assert_eq!(p.layers[0].targets[0], Target::Everyone);
    }
}
