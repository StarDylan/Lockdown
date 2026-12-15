//! People (notifications.md): everyone's list, and each person's contact
//! methods, notification rules and recent notifications. People edit their
//! own; admins can edit anyone's.

use super::auth::Layout;
use super::view::IncidentRow;
use super::{not_found, render, St, User, WebError, WebResult};
use crate::db::{self, ContactMethod, IncidentFilter, Person, Rule};
use crate::model::{Level, MethodKind, Status, Urgency};
use crate::time::{ago, date_time};
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;

pub(super) async fn load(s: &super::AppState, u: &User, id: i64, edit: bool) -> WebResult<Person> {
    let p = db::person(&s.engine.db, id)
        .await?
        .ok_or_else(|| not_found("such person"))?;
    if edit && p.id != u.person.id && !u.person.is_admin {
        return Err(WebError::Status(
            StatusCode::FORBIDDEN,
            format!(
                "Only {} or an admin can change {}'s notifications.",
                p.name, p.name
            ),
        ));
    }
    Ok(p)
}

struct Row {
    p: Person,
    methods: usize,
    rules: usize,
    policies: usize,
    unreachable: bool,
}

#[derive(Template)]
#[template(path = "people.html")]
struct ListPage {
    l: Layout,
    rows: Vec<Row>,
}

pub async fn list(State(s): St, u: User) -> WebResult<Response> {
    let db = &s.engine.db;
    let mut rows = vec![];
    for p in db::people(db).await? {
        rows.push(Row {
            methods: db::contact_methods(db, p.id).await?.len(),
            rules: db::rules(db, p.id, None).await?.len(),
            policies: db::person_policies(db, p.id).await?.len(),
            unreachable: !db::reaches(db, p.id, Urgency::Emergency).await?,
            p,
        });
    }
    Ok(render(&ListPage {
        l: u.layout("people", "People"),
        rows,
    }))
}

struct MethodRow {
    m: ContactMethod,
    kind_label: &'static str,
    /// A desktop's connection: "Online · in use", and whether it's online.
    computer: Option<(String, bool)>,
    styles: String,
    last_used: String,
}

struct SentRow {
    incident: i64,
    label: String,
    result: String,
    reason: String,
    at: String,
}

#[derive(Template)]
#[template(path = "person.html")]
struct PersonPage {
    l: Layout,
    p: Person,
    tab: &'static str,
    can_edit: bool,
    /// Each urgency with its rules, most urgent first.
    levels: Vec<(Level, Vec<Rule>)>,
    methods: Vec<MethodRow>,
    policies: Vec<(i64, String, i64)>,
    /// Every policy, for "Add to a policy" (admins).
    all_policies: Vec<db::Policy>,
    /// It's the signed-in person's own page.
    is_me: bool,
    presence: super::presence::Presence,
    sent: Vec<SentRow>,
    incidents: Vec<IncidentRow>,
    warnings: Vec<String>,
}

#[derive(Deserialize)]
pub struct TabQuery {
    tab: Option<String>,
}

pub async fn page(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    Query(q): Query<TabQuery>,
) -> WebResult<Response> {
    let p = load(&s, &u, id, false).await?;
    let db = &s.engine.db;
    let now = s.engine.now();
    let tab = match q.tab.as_deref() {
        Some("incidents") => "incidents",
        Some("notifications") => "notifications",
        Some("presence") => "presence",
        _ => "rules",
    };
    let devices = db::devices(db, Some(id)).await?;
    let methods = db::contact_methods(db, id)
        .await?
        .into_iter()
        .map(|m| MethodRow {
            computer: devices
                .iter()
                .find(|d| m.kind() == MethodKind::Desktop && d.id == m.address)
                .map(|d| {
                    let r = super::computers::computer_row(&s, d.clone());
                    (r.status, r.online)
                }),
            kind_label: m.kind().label(),
            styles: m
                .kind()
                .styles()
                .iter()
                .map(|(_, l)| *l)
                .collect::<Vec<_>>()
                .join(" · "),
            last_used: m
                .last_used_at
                .map(|t| ago(t, now))
                .unwrap_or_else(|| "Never".into()),
            m,
        })
        .collect();
    let mut missing = vec![];
    for u in Urgency::ALL {
        if !db::reaches(db, id, u).await? {
            missing.push(u.label());
        }
    }
    let warnings = match missing.len() {
        0 => vec![],
        3 => vec![format!(
            "No rule reaches a contact method yet, so {} isn't told about any incident. Pair a computer or add a contact method.",
            p.name
        )],
        _ => vec![format!(
            "No {} rule reaches a contact method yet, so {} isn't told about those incidents.",
            missing.join(" or "),
            p.name
        )],
    };
    let sent = db::person_deliveries(db, id, 50)
        .await?
        .into_iter()
        .map(|d| SentRow {
            incident: d.incident,
            label: d.label,
            result: d.result.replace('_', " "),
            reason: d.reason.unwrap_or_default(),
            at: date_time(d.at),
        })
        .collect();
    let f = IncidentFilter {
        statuses: vec![Status::Triggered, Status::Acknowledged],
        assigned_to: Some(id),
        limit: 50,
        ..IncidentFilter::default()
    };
    let found = db::incidents(db, &f).await?;
    let mut levels = vec![];
    for v in Level::ALL {
        levels.push((v, db::rules(db, id, Some(v)).await?));
    }
    Ok(render(&PersonPage {
        l: u.layout("people", p.name.clone()),
        can_edit: p.id == u.person.id || u.person.is_admin,
        tab,
        levels,
        all_policies: db::policies(db).await?,
        is_me: p.id == u.person.id,
        methods,
        policies: db::person_policies(db, id).await?,
        presence: super::presence::presence(&s, id).await?,
        sent,
        incidents: IncidentRow::many(db, &found, now).await?,
        warnings,
        p,
    }))
}
