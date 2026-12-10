//! Maintenance windows (notifications.md): while one covers a service, new
//! alerts are recorded as suppressed and open no incidents (V21). Anyone
//! signed in can start or end one, like acknowledging.

use super::auth::Layout;
use super::{bad_request, form_values, render, St, User, WebResult};
use crate::db::{self, Service, Window};
use crate::time::{date_time, input_value, parse_input, HOUR, MINUTE};
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

struct Row {
    w: Window,
    state: &'static str,
    from: String,
    to: String,
}

#[derive(Template)]
#[template(path = "maintenance.html")]
struct ListPage {
    l: Layout,
    open: Vec<Row>,
    past: Vec<Row>,
}

pub async fn list(State(s): St, u: User) -> WebResult<Response> {
    let now = s.engine.now();
    let (open, past) = db::windows(&s.engine.db, now).await?;
    let row = |w: Window| Row {
        state: if w.is_active(now) {
            "Now"
        } else if w.is_planned(now) {
            "Planned"
        } else {
            "Ended"
        },
        from: date_time(w.start_at),
        to: date_time(w.end_at),
        w,
    };
    Ok(render(&ListPage {
        l: u.layout("maintenance", "Maintenance"),
        open: open.into_iter().map(row).collect(),
        past: past.into_iter().map(row).collect(),
    }))
}

#[derive(Template)]
#[template(path = "maintenance_new.html")]
struct NewPage {
    l: Layout,
    services: Vec<Service>,
    picked: Vec<i64>,
    start: String,
    end: String,
    description: String,
    error: Option<String>,
}

#[derive(Deserialize)]
pub struct NewQuery {
    service: Option<i64>,
}

pub async fn new_form(State(s): St, u: User, Query(q): Query<NewQuery>) -> WebResult<Response> {
    let now = s.engine.now();
    Ok(render(&NewPage {
        l: u.layout("maintenance", "Plan maintenance"),
        services: db::services(&s.engine.db).await?,
        picked: q.service.into_iter().collect(),
        start: input_value(now),
        end: input_value(now + HOUR),
        description: String::new(),
        error: None,
    }))
}

pub async fn create(State(s): St, u: User, body: Bytes) -> WebResult<Response> {
    let one = |k: &str| form_values(&body, k).pop().unwrap_or_default();
    let picked: Vec<i64> = form_values(&body, "service")
        .iter()
        .filter_map(|x| x.parse().ok())
        .collect();
    let now = s.engine.now();
    let (start, end) = (parse_input(&one("start")), parse_input(&one("end")));
    let description: String = one("description").trim().chars().take(200).collect();
    let error = match (start, end) {
        _ if picked.is_empty() => Some("Pick at least one service."),
        (Some(a), Some(b)) if b <= a => Some("The end must be after the start."),
        (Some(_), Some(b)) if b <= now => Some("That window has already ended."),
        (Some(_), Some(_)) => None,
        _ => Some("Give a start and an end."),
    };
    if let (None, Some(a), Some(b)) = (error, start, end) {
        let a = a.max(now - MINUTE);
        db::create_window(
            &s.engine.db,
            &description,
            a,
            b,
            &picked,
            Some(u.person.id),
            now,
        )
        .await?;
        return Ok(Redirect::to("/maintenance").into_response());
    }
    Ok(render(&NewPage {
        l: u.layout("maintenance", "Plan maintenance"),
        services: db::services(&s.engine.db).await?,
        picked,
        start: one("start"),
        end: one("end"),
        description,
        error: error.map(String::from),
    }))
}

/// "Start maintenance" on a service page: from now, for some hours.
pub async fn start_now(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    body: Bytes,
) -> WebResult<Response> {
    let hours: i64 = form_values(&body, "hours")
        .pop()
        .and_then(|h| h.parse().ok())
        .filter(|h| (1..=168).contains(h))
        .ok_or_else(|| bad_request("Maintenance lasts 1 to 168 hours."))?;
    let db = &s.engine.db;
    let svc = db::service(db, id)
        .await?
        .ok_or_else(|| bad_request("There's no such service."))?;
    let now = s.engine.now();
    let text = format!("Started from {} by {}", svc.name, u.person.name);
    db::create_window(
        db,
        &text,
        now,
        now + hours * HOUR,
        &[id],
        Some(u.person.id),
        now,
    )
    .await?;
    Ok(Redirect::to(&format!("/services/{id}")).into_response())
}

/// Ends a current window now, or cancels a planned one.
pub async fn end(State(s): St, _u: User, Path(id): Path<i64>, body: Bytes) -> WebResult<Response> {
    db::end_window(&s.engine.db, id, s.engine.now()).await?;
    let back = form_values(&body, "back")
        .pop()
        .filter(|b| b.starts_with('/') && !b.starts_with("//"))
        .unwrap_or_else(|| "/maintenance".into());
    Ok(Redirect::to(&back).into_response())
}
