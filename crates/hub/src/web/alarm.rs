//! One alarm's page: header, timeline, people, deliveries and labels.

use super::alarms::{card, names, Card};
use super::{not_found, render, Layout, St, User, WebResult};
use crate::db;
use crate::time::clock_time_seconds;
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::Html;
use serde_json::Value;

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
    /// Just acked or cleared: what happened, and the action that undoes it.
    undo: Option<Undo>,
    reasons: Vec<(String, String)>,
}

pub struct Undo {
    pub text: &'static str,
    pub slug: &'static str,
}

#[derive(serde::Deserialize)]
pub struct DetailQuery {
    #[serde(default)]
    done: String,
}

pub(super) fn event_text(action: &str, data: &Value, reason: Option<&str>) -> String {
    let via = data["via"]
        .as_str()
        .map(|v| format!(" from {v}"))
        .unwrap_or_default();
    match action {
        "triggered" => "Triggered.".into(),
        "ack" => format!("acknowledged{via}."),
        "unack" => match data["why"].as_str() {
            Some("snooze_end") => "Snooze ended: back to Triggered.".into(),
            _ => format!("marked it as triggered{via}."),
        },
        "all_clear" => format!("pressed All clear ({}){via}.", reason.unwrap_or("Other")),
        "note" => data["text"]
            .as_str()
            .unwrap_or("edited the note.")
            .to_string(),
        "reopen" => format!("reopened it{via}."),
        "escalate" => format!("escalated to layer {}{via}.", data["layer"]),
        "snooze" => format!("{}{via}.", data["text"].as_str().unwrap_or("snoozed")),
        _ => data["text"].as_str().unwrap_or(action).to_string(),
    }
}

pub async fn detail(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    Query(q): Query<DetailQuery>,
) -> WebResult<Html<String>> {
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
    let undo = match q.done.as_str() {
        "ack" if c.more.iter().any(|(k, _)| k == "unack") => Some(Undo {
            text: "You acknowledged it.",
            slug: "unack",
        }),
        "all-clear" if c.more.iter().any(|(k, _)| k == "reopen") => Some(Undo {
            text: "All clear: it's resolved.",
            slug: "reopen",
        }),
        _ => None,
    };
    Ok(render(&AlarmPage {
        undo,
        reasons: super::sheet::reasons(),
        l: u.page("alarms", a.title.clone()).live(),
        labels: a.labels().into_iter().collect(),
        crumb: String::new(),
        c,
        timeline,
        deliveries,
    }))
}
