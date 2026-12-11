//! Maintenance windows (notifications.md): while one covers a service, new
//! alerts are recorded as suppressed and open no incidents (V21). Anyone
//! signed in can start, change or end one, like acknowledging. Times read
//! as "starts in 2 h · lasts 4 h", with the exact time on hover (V46).

use super::auth::Layout;
use super::maintenance_form::Form;
use super::{bad_request, form_values, not_found, render, St, User, WebResult};
use crate::db::{self, Service, Suppressed, Window, WindowFields};
use crate::time::{date_time, relative, span, Millis, HOUR};
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

/// One window as the pages show it.
pub struct Row {
    pub w: Window,
    /// "Now", "Planned" or "Ended".
    pub state: &'static str,
    /// "Ends in 35 min", "Starts in 2 h" or "Ended 3 h ago".
    pub when: String,
    /// "Lasts 4 h" (or "Lasted").
    pub length: String,
    /// The exact times, for the hover.
    pub exact: String,
    pub covers: String,
}

impl Row {
    pub fn new(w: Window, now: Millis) -> Row {
        let (state, when) = if w.is_active(now) {
            ("Now", format!("Ends {}", relative(w.end_at, now)))
        } else if w.is_planned(now) {
            ("Planned", format!("Starts {}", relative(w.start_at, now)))
        } else {
            ("Ended", format!("Ended {}", relative(w.end_at, now)))
        };
        let verb = if state == "Ended" { "Lasted" } else { "Lasts" };
        Row {
            state,
            when,
            length: format!("{verb} {}", span(w.end_at - w.start_at)),
            exact: format!("{} to {}", date_time(w.start_at), date_time(w.end_at)),
            covers: if w.all_services {
                "Everything".into()
            } else {
                w.service_names.clone()
            },
            w,
        }
    }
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
    Ok(render(&ListPage {
        l: u.layout("maintenance", "Maintenance"),
        open: open.into_iter().map(|w| Row::new(w, now)).collect(),
        past: past.into_iter().map(|w| Row::new(w, now)).collect(),
    }))
}

/// The plan form, and a window's page: its form, and what it suppressed.
#[derive(Template)]
#[template(path = "maintenance_new.html")]
struct FormPage {
    l: Layout,
    services: Vec<Service>,
    f: Form,
    /// The window being changed, if it exists.
    row: Option<Row>,
    suppressed: Vec<(Suppressed, String)>,
    /// It has begun, so its start can't move.
    started: bool,
    /// It's over, so nothing changes.
    ended: bool,
    error: Option<String>,
}

#[derive(Deserialize)]
pub struct NewQuery {
    service: Option<i64>,
}

pub async fn new_form(State(s): St, u: User, Query(q): Query<NewQuery>) -> WebResult<Response> {
    let f = Form::blank(q.service, s.engine.now());
    page(&s, &u, f, None, None).await
}

async fn page(
    s: &super::AppState,
    u: &User,
    f: Form,
    row: Option<Row>,
    error: Option<String>,
) -> WebResult<Response> {
    let db = &s.engine.db;
    let now = s.engine.now();
    let suppressed = match &row {
        Some(r) => db::suppressed_alerts(db, r.w.id, 200)
            .await?
            .into_iter()
            .map(|x| {
                let ago = relative(x.at, now);
                (x, ago)
            })
            .collect(),
        None => vec![],
    };
    let title = if row.is_some() {
        "Maintenance window"
    } else {
        "Plan maintenance"
    };
    let state = row.as_ref().map(|r| r.state);
    Ok(render(&FormPage {
        l: u.layout("maintenance", title),
        started: state.is_some_and(|s| s != "Planned"),
        ended: state == Some("Ended"),
        services: db::services(db).await?,
        f,
        row,
        suppressed,
        error,
    }))
}

pub async fn create(State(s): St, u: User, body: Bytes) -> WebResult<Response> {
    let f = Form::read(&body);
    let now = s.engine.now();
    match f.check(now, None) {
        Ok(w) => {
            db::create_window(&s.engine.db, &w, Some(u.person.id), now).await?;
            Ok(Redirect::to("/maintenance").into_response())
        }
        Err(e) => page(&s, &u, f, None, Some(e)).await,
    }
}

async fn load(s: &super::AppState, id: i64) -> WebResult<Window> {
    db::window(&s.engine.db, id)
        .await?
        .ok_or_else(|| not_found("such maintenance window"))
}

pub async fn show(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    let w = load(&s, id).await?;
    let now = s.engine.now();
    let f = Form::of(&w, db::window_services(&s.engine.db, id).await?, now);
    page(&s, &u, f, Some(Row::new(w, now)), None).await
}

pub async fn update(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    body: Bytes,
) -> WebResult<Response> {
    let w = load(&s, id).await?;
    let now = s.engine.now();
    if w.end_at <= now {
        return Err(bad_request("That window has ended, so it can't change."));
    }
    let f = Form::read(&body);
    let started = (w.start_at <= now).then_some(w.start_at);
    match f.check(now, started) {
        Ok(fields) => {
            db::update_window(&s.engine.db, id, &fields).await?;
            Ok(Redirect::to("/maintenance").into_response())
        }
        Err(e) => page(&s, &u, f, Some(Row::new(w, now)), Some(e)).await,
    }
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
    let w = WindowFields {
        description: format!("Started from {} by {}", svc.name, u.person.name),
        start: now,
        end: now + hours * HOUR,
        everything: false,
        services: vec![id],
    };
    db::create_window(db, &w, Some(u.person.id), now).await?;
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
