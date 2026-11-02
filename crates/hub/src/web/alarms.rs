//! Alarms: the live list and one alarm's detail and timeline.

use super::{not_found, render, Layout, St, User, WebResult};
use crate::db::{self, AlarmRow};
use crate::engine::Engine;
use crate::time::{clock_time, clock_time_seconds, human_duration};
use anyhow::Result;
use askama::Template;
use axum::extract::{Path, State};
use axum::response::Html;
use lockdown_protocol::Level;
use serde_json::Value;
use std::collections::HashMap;

pub use super::history::history;
pub use super::sheet::{act, sheet};

#[derive(Clone)]
pub struct Ack {
    pub name: String,
    /// "2:26 AM" once they've acked.
    pub acked: Option<String>,
}

/// One alarm as a row on the list and the header of its page.
#[derive(Clone)]
pub struct Card {
    pub id: i64,
    pub title: String,
    pub level: i64,
    pub level_name: String,
    pub state: String,
    /// triggered | acknowledged | resolved | waiting | held, for styling.
    pub state_key: &'static str,
    /// "Critical", and the level number for "L3".
    pub level_word: &'static str,
    pub drill: bool,
    pub acked_count: usize,
    /// "Step 3 (Everyone) at 2:34 AM" while escalation is pending.
    pub next: String,
    /// How it ends: by the source recovering, or when someone acks.
    pub ends: &'static str,
    pub since: String,
    pub ago: String,
    pub route: String,
    pub step: String,
    pub people: Vec<Ack>,
    pub actions: Vec<(String, String)>,
}

pub async fn names(engine: &Engine) -> Result<HashMap<String, String>> {
    Ok(db::people(&engine.db)
        .await?
        .into_iter()
        .map(|p| (p.id, p.name))
        .collect())
}

pub async fn card(engine: &Engine, a: &AlarmRow, me: &str) -> Result<Card> {
    let now = engine.clock.now();
    let names = names(engine).await?;
    let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_string());
    let acks = db::acks(&engine.db, a.id).await?;
    let mut ids: Vec<String> = db::deliveries(&engine.db, a.id)
        .await?
        .into_iter()
        .filter(|d| d.kind == "push" || d.kind == "desktop")
        .map(|d| d.person_id)
        .collect();
    ids.extend(acks.iter().map(|(p, _)| p.clone()));
    ids.sort();
    ids.dedup();
    let people = ids
        .iter()
        .map(|id| Ack {
            name: name(id),
            acked: acks
                .iter()
                .find(|(p, _)| p == id)
                .map(|(_, at)| clock_time(*at)),
        })
        .collect();
    let route = engine.route(&a.route);
    let step = match route.steps.get((a.current_step.max(1) - 1) as usize) {
        Some(s) if a.current_step > 0 => format!(
            "step {} of {} ({})",
            a.current_step,
            route.steps.len(),
            engine.chain_name(&s.chain_slug).await
        ),
        _ => String::new(),
    };
    let state = match (a.state.as_str(), a.held, a.waiting) {
        ("resolved", _, _) => match a.resolved_by.as_deref() {
            Some("all_clear") => "Resolved (All clear)".to_string(),
            Some("event_ack") => "Resolved (acknowledged event)".to_string(),
            _ => "Resolved by Grafana".to_string(),
        },
        (_, true, _) => "Quiet: depends on another active alarm".to_string(),
        ("triggered", _, true) => "Triggered · waiting for someone to match".to_string(),
        ("triggered", _, _) => "Triggered".to_string(),
        _ => "Acknowledged".to_string(),
    };
    let state_key = match (a.state.as_str(), a.held, a.waiting) {
        ("resolved", _, _) => "resolved",
        (_, true, _) => "held",
        ("triggered", _, true) => "waiting",
        ("triggered", _, _) => "triggered",
        _ => "acknowledged",
    };
    let next = match engine.next_step_due(a.id).await? {
        Some((n, due)) if state_key == "triggered" => {
            let chain = match route.steps.get(n as usize - 1) {
                Some(s) => engine.chain_name(&s.chain_slug).await,
                None => String::new(),
            };
            format!("Step {n} ({chain}) at {}", clock_time(due))
        }
        _ => String::new(),
    };
    let acked_count = acks.len();
    let actions = engine
        .allowed_actions(a, me)
        .await?
        .into_iter()
        .map(|k| (k.slug().to_string(), k.label().to_string()))
        .collect();
    Ok(Card {
        id: a.id,
        title: a.title.clone(),
        level: a.level,
        level_name: a.level().to_string(),
        state,
        state_key,
        level_word: a.level().display_name(),
        drill: a.is_drill,
        acked_count,
        next,
        ends: if a.kind == "event" {
            "Ends when someone acknowledges it"
        } else {
            "Ends when the source recovers or on All clear"
        },
        since: clock_time(a.fired_at),
        ago: human_duration(a.resolved_at.unwrap_or(now) - a.fired_at),
        route: a.route.clone(),
        step,
        people,
        actions,
    })
}

#[derive(Template)]
#[template(path = "alarms.html")]
struct AlarmsPage {
    l: Layout,
    needs: Vec<Card>,
    acked: Vec<Card>,
    chips: Vec<(i64, String, usize)>,
    waiting: usize,
}

pub async fn index(State(s): St, u: User) -> WebResult<Html<String>> {
    let active = db::active_alarms(&s.engine.db).await?;
    let mut cards = vec![];
    for a in &active {
        cards.push(card(&s.engine, a, &u.person.id).await?);
    }
    let chips = Level::ALL
        .iter()
        .rev()
        .map(|l| {
            let n = active
                .iter()
                .filter(|a| a.level == i64::from(l.number()))
                .count();
            (i64::from(l.number()), l.display_name().to_string(), n)
        })
        .filter(|(_, _, n)| *n > 0)
        .collect();
    Ok(render(&AlarmsPage {
        l: u.page("alarms", "Alarms").live(),
        waiting: active.iter().filter(|a| a.waiting).count(),
        needs: cards
            .iter()
            .filter(|c| matches!(c.state_key, "triggered" | "waiting"))
            .cloned()
            .collect(),
        acked: cards
            .into_iter()
            .filter(|c| !matches!(c.state_key, "triggered" | "waiting"))
            .collect(),
        chips,
    }))
}

pub struct TimelineRow {
    pub time: String,
    pub who: String,
    pub text: String,
    pub note: Option<String>,
}

pub struct DeliveryRow {
    pub time: String,
    pub person: String,
    pub channel: String,
    pub kind: String,
    pub ok: bool,
    pub error: String,
}

#[derive(Template)]
#[template(path = "alarm.html")]
struct AlarmPage {
    l: Layout,
    c: Card,
    /// Empty on the alarm's own page (the hero shows its actions).
    crumb: String,
    timeline: Vec<TimelineRow>,
    deliveries: Vec<DeliveryRow>,
    labels: Vec<(String, String)>,
}

fn event_text(action: &str, data: &Value, reason: Option<&str>) -> String {
    let via = data["via"]
        .as_str()
        .map(|v| format!(" from {v}"))
        .unwrap_or_default();
    match action {
        "triggered" => "Triggered.".into(),
        "ack" => format!("acknowledged{via}."),
        "unack" => match data["why"].as_str() {
            Some("snooze_end") => "Snooze ended: back to Triggered.".into(),
            Some("ack_timeout") => "Ack timed out: back to Triggered.".into(),
            _ => format!("marked it as triggered{via}."),
        },
        "all_clear" => format!("pressed All clear ({}){via}.", reason.unwrap_or("Other")),
        "note" => "added a note.".into(),
        "reopen" => format!("reopened it{via}."),
        "escalate" => format!("escalated to step {}{via}.", data["step"]),
        "snooze" => format!("{}{via}.", data["text"].as_str().unwrap_or("snoozed")),
        _ => data["text"].as_str().unwrap_or(action).to_string(),
    }
}

pub async fn detail(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Html<String>> {
    let a = db::alarm(&s.engine.db, id)
        .await?
        .ok_or_else(|| not_found("That alarm"))?;
    let names = names(&s.engine).await?;
    let name = |id: &Option<String>| {
        id.as_ref()
            .map(|i| names.get(i).cloned().unwrap_or_else(|| i.clone()))
            .unwrap_or_default()
    };
    let timeline = db::alarm_events(&s.engine.db, id)
        .await?
        .into_iter()
        .map(|e| {
            let data: Value = e
                .data_json
                .as_deref()
                .and_then(|d| serde_json::from_str(d).ok())
                .unwrap_or_default();
            TimelineRow {
                time: clock_time_seconds(e.at),
                who: name(&e.actor_person_id),
                text: event_text(&e.action, &data, e.reason.as_deref()),
                note: e.note,
            }
        })
        .collect();
    let deliveries = db::deliveries(&s.engine.db, id)
        .await?
        .into_iter()
        .map(|d| DeliveryRow {
            time: clock_time_seconds(d.sent_at),
            person: name(&Some(d.person_id)),
            channel: d.channel,
            kind: d.kind.replace('_', " "),
            ok: d.outcome == "sent",
            error: d.error.unwrap_or_default(),
        })
        .collect();
    let c = card(&s.engine, &a, &u.person.id).await?;
    Ok(render(&AlarmPage {
        l: u.page("alarms", a.title.clone()).live(),
        labels: a.labels().into_iter().collect(),
        crumb: String::new(),
        c,
        timeline,
        deliveries,
    }))
}
