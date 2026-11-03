//! My rules (D55): how each person is told about an alarm that reaches
//! them, per level. Each person edits their own; admins can edit anyone's.

use super::{forbidden, not_found, render, Layout, St, User, WebResult};
use crate::db;
use crate::escalation::{Channel, Rule};
use askama::Template;
use axum::extract::{Path, RawForm, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use lockdown_protocol::Level;
use serde_json::json;

pub struct RuleView {
    pub delay: i64,
    pub channel: &'static str,
}

pub struct LevelView {
    /// The stored level number, for the badge and form names.
    pub n: u8,
    pub name: &'static str,
    /// What this level looks like on each surface.
    pub about: &'static str,
    pub rules: Vec<RuleView>,
}

#[derive(Template)]
#[template(path = "rules.html")]
struct RulesPage {
    l: Layout,
    person_id: String,
    person_name: String,
    mine: bool,
    can_edit: bool,
    levels: Vec<LevelView>,
    channels: Vec<(&'static str, &'static str)>,
    saved: bool,
}

fn about(level: Level) -> &'static str {
    match level {
        Level::Emergency => "Phone: critical alert, sounds through silent and Focus. Computer: full-screen CODE RED with sound.",
        Level::Critical => "Phone: critical alert. Computer: hazard-striped popup, then an amber frame until it's resolved.",
        Level::High => "Phone: time-sensitive push. Computer: a card in the corner until it's acknowledged.",
        Level::Low => "Phone: quiet push. Computer: a small card in the corner until it's acknowledged.",
    }
}

fn may_edit(u: &User, person: &str) -> bool {
    u.person.id == person || u.is_admin()
}

async fn page(
    s: &super::AppState,
    u: &User,
    person: &str,
    rules: Vec<Rule>,
    saved: bool,
) -> WebResult<Html<String>> {
    let p = db::person(&s.engine.db, person)
        .await?
        .ok_or_else(|| not_found("That person"))?;
    let levels = Level::ALL
        .iter()
        .rev()
        .map(|&level| LevelView {
            n: level.number(),
            name: level.display_name(),
            about: about(level),
            rules: rules
                .iter()
                .filter(|r| r.level == level)
                .map(|r| RuleView {
                    delay: r.delay_minutes,
                    channel: r.channel.as_str(),
                })
                .collect(),
        })
        .collect();
    let mine = p.id == u.person.id;
    Ok(render(&RulesPage {
        l: u.page(
            if mine { "rules" } else { "people" },
            if mine {
                "My rules".to_string()
            } else {
                format!("{}'s rules", p.name)
            },
        ),
        can_edit: may_edit(u, &p.id),
        person_id: p.id,
        person_name: p.name,
        mine,
        levels,
        channels: [Channel::Phone, Channel::Desktop]
            .iter()
            .map(|c| (c.as_str(), c.label()))
            .collect(),
        saved,
    }))
}

pub async fn mine(u: User) -> Redirect {
    Redirect::to(&format!("/rules/{}", u.person.id))
}

pub async fn edit(State(s): St, u: User, Path(person): Path<String>) -> WebResult<Html<String>> {
    let rules = db::rules(&s.engine.db, &person).await?;
    page(&s, &u, &person, rules, false).await
}

/// Reads the form: for level `n`, `n<n>` rules, each with `d<n>_<i>`
/// (minutes) and `c<n>_<i>` (channel). `op` is `save`, `add-<n>` or
/// `remove-<n>-<i>`.
fn parse(form: &[(String, String)]) -> (Vec<Rule>, String) {
    let get = |k: &str| {
        form.iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.trim().to_string())
            .unwrap_or_default()
    };
    let op = get("op");
    let mut rules = vec![];
    for level in Level::ALL.iter().rev() {
        let n = level.number();
        let count: usize = get(&format!("n{n}")).parse().unwrap_or(0).min(30);
        for i in 0..count {
            if op == format!("remove-{n}-{i}") {
                continue;
            }
            let Some(channel) = Channel::parse(&get(&format!("c{n}_{i}"))) else {
                continue;
            };
            rules.push(Rule {
                level: *level,
                delay_minutes: get(&format!("d{n}_{i}"))
                    .parse()
                    .unwrap_or(0)
                    .clamp(0, 24 * 60),
                channel,
            });
        }
        if op == format!("add-{n}") {
            let delay = rules
                .iter()
                .filter(|r| r.level == *level)
                .map(|r| r.delay_minutes)
                .max()
                .map_or(0, |d| d + 5);
            rules.push(Rule {
                level: *level,
                delay_minutes: delay,
                channel: Channel::Phone,
            });
        }
    }
    rules.sort_by_key(|r| (std::cmp::Reverse(r.level), r.delay_minutes));
    (rules, op)
}

pub async fn save(
    State(s): St,
    u: User,
    Path(person): Path<String>,
    RawForm(body): RawForm,
) -> WebResult<Response> {
    if !may_edit(&u, &person) {
        return Err(forbidden());
    }
    let form: Vec<(String, String)> = url::form_urlencoded::parse(&body).into_owned().collect();
    let (rules, op) = parse(&form);
    if op != "save" {
        return Ok(page(&s, &u, &person, rules, false).await?.into_response());
    }
    db::save_rules(&s.engine.db, &person, &rules).await?;
    let summary: Vec<String> = rules
        .iter()
        .map(|r| {
            format!(
                "{} +{}m {}",
                r.level.code(),
                r.delay_minutes,
                r.channel.as_str()
            )
        })
        .collect();
    db::audit(
        &s.engine.db,
        s.engine.clock.now(),
        Some(&u.person.id),
        "rules",
        &person,
        &json!({ "rules": summary }),
    )
    .await?;
    Ok(page(&s, &u, &person, rules, true).await?.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rules_and_ops() {
        let f: Vec<(String, String)> = [
            ("n4", "2"),
            ("d4_0", "0"),
            ("c4_0", "phone"),
            ("d4_1", "5"),
            ("c4_1", "desktop"),
            ("n1", "1"),
            ("d1_0", "0"),
            ("c1_0", "desktop"),
            ("op", "remove-4-0"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let (rules, op) = parse(&f);
        assert_eq!(op, "remove-4-0");
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].level, Level::Emergency);
        assert_eq!(rules[0].channel, Channel::Desktop);
        assert_eq!(rules[1].level, Level::Low);

        let mut f2 = f.clone();
        f2.pop();
        f2.push(("op".into(), "add-4".into()));
        let (rules, _) = parse(&f2);
        let e: Vec<_> = rules
            .iter()
            .filter(|r| r.level == Level::Emergency)
            .collect();
        assert_eq!(e.len(), 3);
        assert_eq!(e[2].delay_minutes, 10);
    }
}
