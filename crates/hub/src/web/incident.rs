//! One incident's page (ui.md): header and actions, alerts, timeline,
//! details and source data.

use super::auth::Layout;
use super::view::{self, AlertRow, IncidentRow, LogRow};
use super::{bad_request, not_found, render, St, User, WebResult};
use crate::db;
use crate::model::{Priority, Urgency};
use crate::time::date_time;
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

#[derive(Template)]
#[template(path = "incident.html")]
struct Page {
    l: Layout,
    i: IncidentRow,
    alerts: Vec<AlertRow>,
    log: Vec<LogRow>,
    created: String,
    acked: String,
    resolved: String,
    dedup: String,
    details: Vec<(String, String)>,
    links: Vec<(String, String)>,
    priority_value: String,
}

#[derive(Template)]
#[template(path = "_timeline.html")]
struct TimelinePart {
    i: IncidentRow,
    log: Vec<LogRow>,
}

#[derive(Deserialize)]
pub struct PartialQuery {
    partial: Option<String>,
}

pub async fn page(
    State(s): St,
    u: User,
    Path(n): Path<i64>,
    Query(q): Query<PartialQuery>,
) -> WebResult<Response> {
    let db = &s.engine.db;
    let inc = db::incident(db, n)
        .await?
        .ok_or_else(|| not_found(&format!("incident #{n}")))?;
    let i = IncidentRow::new(&inc, s.engine.now());
    let log: Vec<LogRow> = db::timeline(db, n).await?.iter().map(LogRow::new).collect();
    if q.partial.is_some() {
        return Ok(render(&TimelinePart { i, log }));
    }
    let alerts = db::alerts_for(db, n).await?;
    // The dedup key shown is the first alert's. Source data comes from the
    // oldest alert that has any.
    let first = alerts.last();
    let (details, links) = alerts
        .iter()
        .rev()
        .map(|a| {
            let v = serde_json::from_str(&a.details_json).unwrap_or_default();
            (view::details(&v), view::links(&a.links_json))
        })
        .find(|(d, l)| !d.is_empty() || !l.is_empty())
        .unwrap_or_default();
    let by = |name: &Option<String>| {
        name.as_ref()
            .map(|n| format!(" by {n}"))
            .unwrap_or_default()
    };
    Ok(render(&Page {
        l: u.layout("incidents", format!("#{n} {}", inc.title)),
        created: date_time(inc.created_at),
        acked: inc
            .acknowledged_at
            .map(|t| format!("{}{}", date_time(t), by(&inc.acknowledged_by_name)))
            .unwrap_or_default(),
        resolved: inc.resolved_at.map(date_time).unwrap_or_default(),
        dedup: first.map(|a| a.dedup_key.clone()).unwrap_or_default(),
        priority_value: inc.priority().map(|p| p.label()).unwrap_or_default(),
        alerts: alerts.iter().map(AlertRow::new).collect(),
        details,
        links,
        log,
        i,
    }))
}

#[derive(Deserialize)]
pub struct NoteForm {
    text: String,
}

pub async fn add_note(
    State(s): St,
    u: User,
    Path(n): Path<i64>,
    Form(f): Form<NoteForm>,
) -> WebResult<Response> {
    if f.text.trim().is_empty() {
        return Err(bad_request("The note is empty."));
    }
    s.engine.add_note(n, &u.actor(), &f.text).await?;
    Ok(Redirect::to(&format!("/incidents/{n}")).into_response())
}

#[derive(Deserialize)]
pub struct ValueForm {
    value: String,
}

pub async fn urgency(
    State(s): St,
    u: User,
    Path(n): Path<i64>,
    Form(f): Form<ValueForm>,
) -> WebResult<Response> {
    let urgency = Urgency::parse(&f.value).ok_or_else(|| bad_request("Urgency is high or low."))?;
    s.engine.set_urgency(n, &u.actor(), urgency).await?;
    Ok(Redirect::to(&format!("/incidents/{n}")).into_response())
}

pub async fn priority(
    State(s): St,
    u: User,
    Path(n): Path<i64>,
    Form(f): Form<ValueForm>,
) -> WebResult<Response> {
    let p = match f.value.trim() {
        "" | "none" => None,
        v => Some(Priority::parse(v).ok_or_else(|| bad_request("Priority is P1 to P5, or none."))?),
    };
    s.engine.set_priority(n, &u.actor(), p).await?;
    Ok(Redirect::to(&format!("/incidents/{n}")).into_response())
}
