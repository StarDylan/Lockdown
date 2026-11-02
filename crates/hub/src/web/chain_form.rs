//! The chain builder's form: chains to and from form fields, the dropdown
//! choices, and one-line summaries.

use crate::db;
use crate::engine::Engine;
use crate::routing::{Audience, Chain, Channel, Filter, IfNobody, Target};
use anyhow::Result;
use lockdown_protocol::Level;
use std::collections::HashMap;

pub struct TargetRow {
    pub audience: String,
    pub filter: String,
    pub channel: String,
}

pub struct ChainForm {
    pub slug: String,
    pub name: String,
    pub if_nobody: String,
    pub targets: Vec<TargetRow>,
    pub preview_level: String,
    pub preview_person: String,
    pub preview_backup: String,
}

/// Choices for the dropdowns.
pub struct Opts {
    pub audiences: Vec<(String, String)>,
    pub filters: Vec<(String, String)>,
    pub channels: Vec<(String, String)>,
    pub if_nobody: Vec<(String, String)>,
    pub levels: Vec<(String, String)>,
    pub people: Vec<(String, String)>,
}

fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

const FILTERS: [(&str, &str); 6] = [
    ("none", "anyone"),
    ("home", "who's home"),
    ("away", "who's away"),
    ("at_computer", "at a computer"),
    ("awake", "awake"),
    ("free", "not in a meeting"),
];
const CHANNELS: [(&str, &str); 4] = [
    ("all_devices", "all devices"),
    (
        "where_you_are",
        "where they are (computer in use, else phone)",
    ),
    ("phone", "phone"),
    ("desktop", "computer"),
];

impl Opts {
    pub async fn load(engine: &Engine) -> Result<Opts> {
        let people = db::people(&engine.db).await?;
        let mut audiences = pairs(&[
            ("everyone", "Everyone"),
            ("alarm_person", "The person on the alarm ($person)"),
            ("backup", "Their backup ($backup)"),
            ("role:admin", "Admins"),
        ]);
        audiences.extend(
            people
                .iter()
                .map(|p| (format!("person:{}", p.id), p.name.clone())),
        );
        Ok(Opts {
            audiences,
            filters: pairs(&FILTERS),
            channels: pairs(&CHANNELS),
            if_nobody: pairs(&[
                ("skip", "Skip this step"),
                ("wait", "Wait until someone matches"),
                ("everyone", "Everyone's phones"),
            ]),
            levels: Level::ALL
                .iter()
                .map(|l| (l.label().to_string(), l.to_string()))
                .collect(),
            people: people.into_iter().map(|p| (p.id, p.name)).collect(),
        })
    }
}

fn audience_value(a: &Audience) -> String {
    match a {
        Audience::Everyone => "everyone".into(),
        Audience::AlarmPerson => "alarm_person".into(),
        Audience::Backup => "backup".into(),
        Audience::Role { role } => format!("role:{role}"),
        Audience::Person { id } => format!("person:{id}"),
    }
}

fn audience(v: &str) -> Audience {
    match v {
        "alarm_person" => Audience::AlarmPerson,
        "backup" => Audience::Backup,
        _ => match v.split_once(':') {
            Some(("role", r)) => Audience::Role { role: r.into() },
            Some(("person", p)) => Audience::Person { id: p.into() },
            _ => Audience::Everyone,
        },
    }
}

fn enum_value<T: serde::Serialize>(t: &T) -> String {
    serde_json::to_value(t)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn enum_parse<T: serde::de::DeserializeOwned>(v: &str, d: T) -> T {
    serde_json::from_value(serde_json::Value::String(v.into())).unwrap_or(d)
}

impl ChainForm {
    pub fn from_chain(c: &Chain) -> ChainForm {
        ChainForm {
            slug: c.slug.clone(),
            name: c.name.clone(),
            if_nobody: c.if_nobody.as_str().into(),
            targets: c
                .targets
                .iter()
                .map(|t| TargetRow {
                    audience: audience_value(&t.audience),
                    filter: enum_value(&t.filter),
                    channel: enum_value(&t.channel),
                })
                .collect(),
            preview_level: "warning".into(),
            preview_person: String::new(),
            preview_backup: String::new(),
        }
    }

    pub fn chain(&self) -> Chain {
        Chain {
            slug: self.slug.clone(),
            name: self.name.trim().to_string(),
            if_nobody: IfNobody::parse(&self.if_nobody),
            targets: self
                .targets
                .iter()
                .map(|t| Target {
                    audience: audience(&t.audience),
                    filter: enum_parse(&t.filter, Filter::None),
                    channel: enum_parse(&t.channel, Channel::AllDevices),
                })
                .collect(),
        }
    }
}

/// Reads the posted builder and applies the button that was pressed
/// (add, remove-N, up-N). Returns the form and the `op`.
pub fn parse(slug: &str, raw: &[(String, String)]) -> (ChainForm, String) {
    let get = |k: &str| {
        raw.iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let n: usize = get("n").parse().unwrap_or(0).min(20);
    let mut targets: Vec<TargetRow> = (0..n)
        .map(|i| TargetRow {
            audience: get(&format!("aud_{i}")),
            filter: get(&format!("filter_{i}")),
            channel: get(&format!("channel_{i}")),
        })
        .collect();
    let op = get("op");
    if op == "add" {
        targets.push(TargetRow {
            audience: "everyone".into(),
            filter: "none".into(),
            channel: "phone".into(),
        });
    } else if let Some(i) = op
        .strip_prefix("remove-")
        .and_then(|i| i.parse::<usize>().ok())
    {
        if i < targets.len() {
            targets.remove(i);
        }
    } else if let Some(i) = op.strip_prefix("up-").and_then(|i| i.parse::<usize>().ok()) {
        if i > 0 && i < targets.len() {
            targets.swap(i - 1, i);
        }
    }
    let f = ChainForm {
        slug: slug.to_string(),
        name: get("name"),
        if_nobody: get("if_nobody"),
        targets,
        preview_level: get("preview_level"),
        preview_person: get("preview_person"),
        preview_backup: get("preview_backup"),
    };
    (f, op)
}

/// "Everyone · who's home · all devices → Everyone · anyone · phone".
pub fn summary(c: &Chain, names: &HashMap<String, String>) -> String {
    let label = |list: &[(&str, &str)], v: String| {
        list.iter()
            .find(|(k, _)| *k == v)
            .map(|(_, l)| l.to_string())
            .unwrap_or(v)
    };
    c.targets
        .iter()
        .map(|t| {
            let who = match &t.audience {
                Audience::Everyone => "Everyone".to_string(),
                Audience::AlarmPerson => "$person".into(),
                Audience::Backup => "$backup".into(),
                Audience::Role { role } => format!("{role}s"),
                Audience::Person { id } => names.get(id).cloned().unwrap_or_else(|| id.clone()),
            };
            format!(
                "{who} · {} · {}",
                label(&FILTERS, enum_value(&t.filter)),
                label(&CHANNELS, enum_value(&t.channel))
                    .split(" (")
                    .next()
                    .unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join(" → ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kv(v: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs(v)
    }

    #[test]
    fn round_trips_every_builtin_chain() {
        for c in crate::defaults::builtin_chains() {
            assert_eq!(ChainForm::from_chain(&c).chain(), c);
        }
    }

    #[test]
    fn builder_buttons() {
        let base = [
            ("name", "Desk"),
            ("n", "2"),
            ("aud_0", "everyone"),
            ("filter_0", "at_computer"),
            ("channel_0", "desktop"),
            ("aud_1", "person:sam"),
            ("filter_1", "home"),
            ("channel_1", "phone"),
            ("if_nobody", "wait"),
        ];
        let with = |op: &str| {
            let mut v = kv(&base);
            v.push(("op".into(), op.into()));
            parse("desk", &v).0.chain()
        };
        let c = with("up-1");
        assert_eq!(c.targets[0].audience, Audience::Person { id: "sam".into() });
        assert_eq!(c.if_nobody, IfNobody::Wait);
        assert_eq!(with("remove-0").targets.len(), 1);
        assert_eq!(with("add").targets.len(), 3);
    }
}
