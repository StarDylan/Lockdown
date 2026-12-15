//! Integrations: the list across services, and adding, rotating and
//! deleting them (admin). A key is shown once, with its setup steps (V20).

use super::auth::Layout;
use super::services::service_page;
use super::view::IntegrationRow;
use super::{not_found, render, St, User, WebResult};
use crate::db::{self, KINDS};
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

#[derive(Template)]
#[template(path = "integrations.html")]
struct ListPage {
    l: Layout,
    ha: super::ha::HaCard,
    /// How many alert keys there are, across every service.
    keys: usize,
    /// The last nightly backup, and whether it worked.
    backup: Option<(String, bool)>,
    health: HealthCard,
}

/// The hourly health check (V60): what's wrong now, and the last report.
struct HealthCard {
    /// The monitor's host, when LOCKDOWN_HEARTBEAT_URL is set.
    host: Option<String>,
    problems: Vec<String>,
    /// "Reported at 3:04 PM", with whether the monitor took it.
    last: Option<(String, bool)>,
}

async fn health_card(s: &super::AppState) -> HealthCard {
    let problems = crate::health::problems(&s.engine)
        .await
        .unwrap_or_else(|e| vec![format!("The hub couldn't check itself: {e:#}.")]);
    let last = s.health.last().map(|r| {
        let at = crate::time::clock_time(r.at);
        match (r.error, r.problems.len()) {
            (Some(e), _) => (format!("Couldn't report at {at}: {e}."), false),
            (None, 0) => (format!("Last reported at {at}: all well."), true),
            (None, n) => (format!("Last reported at {at}: {n} problem(s)."), true),
        }
    });
    HealthCard {
        host: s.health.host(),
        problems,
        last,
    }
}

pub async fn list(State(s): St, u: User) -> WebResult<Response> {
    let db = &s.engine.db;
    let keys = db::integrations(db, None).await?.len();
    Ok(render(&ListPage {
        l: u.layout("integrations", "Integrations"),
        ha: super::ha::card(&s).await?,
        keys,
        backup: crate::backup::last_run(db)
            .await?
            .map(|r| (r.describe(), r.error.is_none())),
        health: health_card(&s).await,
    }))
}

/// An integration's setup guide. Right after it's made or given a new key,
/// this is the one page that ever shows the whole key (V20).
#[derive(Template)]
#[template(path = "integration_key.html")]
struct KeyPage {
    l: Layout,
    i: IntegrationRow,
    key: Option<String>,
    kind: String,
    base: String,
    rotated: bool,
}

#[derive(Deserialize)]
pub struct NewForm {
    name: String,
    kind: String,
}

pub async fn create(
    State(s): St,
    u: User,
    Path(service): Path<i64>,
    Form(f): Form<NewForm>,
) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    let svc = db::service(db, service)
        .await?
        .ok_or_else(|| not_found("such service"))?;
    let kind = KINDS
        .iter()
        .map(|k| k.0)
        .find(|k| *k == f.kind)
        .unwrap_or("api");
    let default_name = KINDS
        .iter()
        .find(|k| k.0 == kind)
        .map(|k| k.1)
        .unwrap_or("API");
    let name = match f.name.trim() {
        "" => default_name.to_string(),
        n if n.chars().count() > 80 => {
            let e = Some("The name must be up to 80 characters.".to_string());
            return Ok(render(
                &service_page(&s, &u, service, "integrations", e).await?,
            ));
        }
        n => n.to_string(),
    };
    let now = s.engine.now();
    let (id, key) = db::create_integration(db, service, &name, kind, now).await?;
    db::audit(
        db,
        now,
        Some(u.person.id),
        "integration",
        &id.to_string(),
        &serde_json::json!({ "created": name, "service": svc.name, "kind": kind }),
    )
    .await?;
    key_page(&s, &u, id, Some(key), false).await
}

async fn key_page(
    s: &super::AppState,
    u: &User,
    id: i64,
    key: Option<String>,
    rotated: bool,
) -> WebResult<Response> {
    let db = &s.engine.db;
    let i = db::integration(db, id)
        .await?
        .ok_or_else(|| not_found("such integration"))?;
    let svc = db::service(db, i.service_id)
        .await?
        .ok_or_else(|| not_found("such service"))?;
    Ok(render(&KeyPage {
        l: u.layout("services", format!("{} setup guide", i.name)),
        kind: i.kind.clone(),
        i: IntegrationRow::new(&i, &svc.name, s.engine.now()),
        key,
        base: s.engine.public_url.clone(),
        rotated,
    }))
}

pub async fn rotate(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    db::integration(db, id)
        .await?
        .ok_or_else(|| not_found("such integration"))?;
    let key = db::rotate_integration(db, id).await?;
    db::audit(
        db,
        s.engine.now(),
        Some(u.person.id),
        "integration",
        &id.to_string(),
        &serde_json::json!({ "rotated": true }),
    )
    .await?;
    key_page(&s, &u, id, Some(key), true).await
}

pub async fn delete(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    let i = db::integration(db, id)
        .await?
        .ok_or_else(|| not_found("such integration"))?;
    db::delete_integration(db, id).await?;
    db::forget(db, "integration", &id.to_string()).await?;
    Ok(Redirect::to(&format!("/services/{}/integrations", i.service_id)).into_response())
}

#[derive(Deserialize)]
pub struct WatchForm {
    #[serde(default)]
    expect_every_hours: String,
    #[serde(default)]
    heartbeat_only: Option<String>,
}

/// An integration's health check settings (V61): how often it should send
/// something, and whether its events are only heartbeats.
pub async fn watch(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    Form(f): Form<WatchForm>,
) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    db::integration(db, id)
        .await?
        .ok_or_else(|| not_found("such integration"))?;
    let hours = match f.expect_every_hours.trim() {
        "" => 0,
        h => h.parse::<i64>().unwrap_or(-1),
    };
    if !(0..=720).contains(&hours) {
        return Err(super::bad_request(
            "Expect an event every 1 to 720 hours, or leave it empty for never.",
        ));
    }
    let heartbeat_only = f.heartbeat_only.is_some();
    db::set_integration_watch(db, id, hours, heartbeat_only).await?;
    let change =
        serde_json::json!({ "expect_every_hours": hours, "heartbeat_only": heartbeat_only });
    db::audit(
        db,
        s.engine.now(),
        Some(u.person.id),
        "integration",
        &id.to_string(),
        &change,
    )
    .await?;
    Ok(Redirect::to(&format!("/integrations/{id}")).into_response())
}

/// The setup guide, any time later. The key shows only as its hint.
pub async fn guide(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    key_page(&s, &u, id, None, false).await
}

/// Choosing a type for a new integration: one button per type.
#[derive(Template)]
#[template(path = "integration_new.html")]
struct NewPage {
    l: Layout,
    service_id: i64,
    service: String,
    /// The service's integrations: one of a kind is usually enough.
    existing: Vec<db::Integration>,
}

impl NewPage {
    fn first(&self, kind: &str) -> Option<&db::Integration> {
        self.existing.iter().find(|i| i.kind == kind)
    }
}

pub async fn new_form(State(s): St, u: User, Path(service): Path<i64>) -> WebResult<Response> {
    u.require_admin()?;
    let svc = db::service(&s.engine.db, service)
        .await?
        .ok_or_else(|| not_found("such service"))?;
    Ok(render(&NewPage {
        l: u.layout("services", format!("Add an integration to {}", svc.name)),
        service_id: svc.id,
        existing: db::integrations(&s.engine.db, Some(svc.id)).await?,
        service: svc.name,
    }))
}
