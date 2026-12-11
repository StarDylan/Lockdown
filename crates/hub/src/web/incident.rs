//! One incident's page (ui.md): header and actions, alerts, timeline,
//! details and source data.

use super::auth::Layout;
use super::view::{self, AlertRow, IncidentRow, LogRow};
use super::{bad_request, not_found, render, St, User, WebResult};
use crate::db;
use crate::model::Urgency;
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
    /// The levels, for the urgency picker.
    levels: [Urgency; 3],
    /// The Snooze menu's choices: minutes and label.
    snoozes: [(i64, &'static str); 5],
    assignees: Vec<db::Assignee>,
    /// "Appliances escalation · layer 2 of 3".
    escalation: String,
    editing: Option<i64>,
    /// "Layer 3 (Everyone) at 9:52 PM".
    next_step: String,
    snoozed: String,
    merged_into: Option<i64>,
    told: Vec<Told>,
}

/// One row of "Who's been told".
struct Told {
    name: String,
    initials: String,
    what: String,
    acked: bool,
}

#[derive(Template)]
#[template(path = "_timeline.html")]
struct TimelinePart {
    i: IncidentRow,
    log: Vec<LogRow>,
    /// The note being edited, opened from its Edit link without JavaScript.
    editing: Option<i64>,
}

#[derive(Deserialize)]
pub struct PartialQuery {
    partial: Option<String>,
    /// `?edit=<note id>`: show that note as a form.
    edit: Option<i64>,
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
    let me = u.person.id;
    let log: Vec<LogRow> = db::timeline(db, n)
        .await?
        .iter()
        .map(|l| LogRow::new(l, me))
        .collect();
    let editing = q
        .edit
        .filter(|id| log.iter().any(|l| l.id == *id && l.mine));
    if q.partial.is_some() {
        return Ok(render(&TimelinePart { i, log, editing }));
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
    let assignees = db::assignees(db, n).await?;
    let (escalation, next_step) = escalation(&s, &inc).await?;
    let told = told(&s, &inc, &assignees).await?;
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
        levels: Urgency::ALL,
        snoozes: super::sheet::SNOOZES,
        editing,
        alerts: alerts.iter().map(AlertRow::new).collect(),
        assignees,
        escalation,
        next_step,
        snoozed: inc.snoozed_until.map(date_time).unwrap_or_default(),
        merged_into: inc.merged_into,
        told,
        details,
        links,
        log,
        i,
    }))
}

/// Where escalation is, and what happens next if nobody acknowledges.
async fn escalation(s: &super::AppState, i: &db::Incident) -> anyhow::Result<(String, String)> {
    let Some(pid) = i.policy_id else {
        return Ok((String::new(), String::new()));
    };
    let layers = db::layers(&s.engine.db, pid).await?;
    let name = i.policy_name.clone().unwrap_or_default();
    let mut at = format!("{name} · layer {} of {}", i.layer + 1, layers.len().max(1));
    if i.cycle > 0 {
        at += &format!(", repeat {}", i.cycle);
    }
    let next = match (i.next_escalation_at, i.status()) {
        (Some(t), crate::model::Status::Triggered) => {
            let layer = (i.layer + 1) as usize % layers.len().max(1);
            let who = layers.get(layer).map(|l| l.targets()).unwrap_or_default();
            format!(
                "Layer {} ({who}) at {}",
                layer + 1,
                crate::time::clock_time(t)
            )
        }
        _ => String::new(),
    };
    Ok((at, next))
}

/// Who has been sent what, by person.
async fn told(
    s: &super::AppState,
    i: &db::Incident,
    assignees: &[db::Assignee],
) -> anyhow::Result<Vec<Told>> {
    let deliveries = db::incident_deliveries(&s.engine.db, i.number).await?;
    let mut out: Vec<Told> = vec![];
    for d in deliveries.iter().filter(|d| d.result == "sent") {
        let what = d.label.split(" · ").next().unwrap_or(&d.label).to_string();
        match out.iter_mut().find(|t| t.name == d.person_name) {
            Some(t) if !t.what.split(", ").any(|w| w == what) => t.what += &format!(", {what}"),
            Some(_) => {}
            None => out.push(Told {
                initials: assignees
                    .iter()
                    .find(|a| a.person_id == d.person_id)
                    .map(|a| a.initials())
                    .unwrap_or_else(|| {
                        d.person_name
                            .chars()
                            .take(2)
                            .collect::<String>()
                            .to_uppercase()
                    }),
                name: d.person_name.clone(),
                what,
                acked: i.acknowledged_by == Some(d.person_id),
            }),
        }
    }
    Ok(out)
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
    let urgency = Urgency::parse(&f.value)
        .ok_or_else(|| bad_request("Urgency is emergency, urgent or low."))?;
    s.engine.set_urgency(n, &u.actor(), urgency).await?;
    Ok(Redirect::to(&format!("/incidents/{n}")).into_response())
}

/// Saves an edited note. Only its writer can (V47).
pub async fn edit_note(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    Form(f): Form<NoteForm>,
) -> WebResult<Response> {
    let n = s
        .engine
        .edit_note(id, &u.actor(), &f.text)
        .await
        .map_err(|e| bad_request(e.to_string()))?;
    Ok(Redirect::to(&format!("/incidents/{n}#timeline")).into_response())
}
