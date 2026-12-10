//! Services (ui.md): the list, and each service's Activity, Integrations
//! and Settings tabs. Only admins change setup.

use super::auth::Layout;
use super::view::{IncidentRow, IntegrationRow};
use super::{not_found, render, St, User, WebResult};
use crate::db::{self, Service};
use crate::model::Mapped;
use askama::Template;
use axum::extract::{Path, State};
use axum::response::Response;

pub struct ServiceRow {
    pub s: Service,
    pub triggered: i64,
    pub acknowledged: i64,
    pub integrations: usize,
}

#[derive(Template)]
#[template(path = "services.html")]
struct ListPage {
    l: Layout,
    rows: Vec<ServiceRow>,
}

pub async fn list(State(s): St, u: User) -> WebResult<Response> {
    let db = &s.engine.db;
    let open = db::open_by_service(db).await?;
    let ints = db::integrations(db, None).await?;
    let rows = db::services(db)
        .await?
        .into_iter()
        .map(|svc| {
            let (_, triggered, acknowledged) = open
                .iter()
                .copied()
                .find(|o| o.0 == svc.id)
                .unwrap_or_default();
            let integrations = ints.iter().filter(|i| i.service_id == svc.id).count();
            ServiceRow {
                s: svc,
                triggered,
                acknowledged,
                integrations,
            }
        })
        .collect();
    Ok(render(&ListPage {
        l: u.layout("services", "Services"),
        rows,
    }))
}

/// The service page, one tab at a time.
#[derive(Template)]
#[template(path = "service.html")]
pub struct ServicePage {
    pub l: Layout,
    pub s: Service,
    pub tab: &'static str,
    pub triggered: i64,
    pub incidents: Vec<IncidentRow>,
    pub integrations: Vec<IntegrationRow>,
    pub base: String,
    pub error: Option<String>,
    pub policies: Vec<db::Policy>,
    pub mapping: Vec<(&'static str, Mapped)>,
    /// "until 3:15 PM", if a maintenance window covers it now.
    pub maintenance: Option<(i64, String)>,
    pub suppressed: Vec<SuppressedRow>,
}

pub struct SuppressedRow {
    pub title: String,
    pub source: String,
    pub at: String,
}

pub async fn service_page(
    st: &super::AppState,
    u: &User,
    id: i64,
    tab: &'static str,
    error: Option<String>,
) -> WebResult<ServicePage> {
    let db = &st.engine.db;
    let s = db::service(db, id)
        .await?
        .ok_or_else(|| not_found("such service"))?;
    let now = st.engine.now();
    let incidents: Vec<IncidentRow> = db::service_incidents(db, id, 25)
        .await?
        .iter()
        .map(|i| IncidentRow::new(i, now))
        .collect();
    let triggered = incidents.iter().filter(|i| i.status == "triggered").count() as i64;
    let integrations = db::integrations(db, Some(id))
        .await?
        .iter()
        .map(|i| IntegrationRow::new(i, &s.name))
        .collect();
    let maintenance = db::service_windows(db, id, now)
        .await?
        .into_iter()
        .find(|w| w.is_active(now))
        .map(|w| (w.id, format!("until {}", crate::time::date_time(w.end_at))));
    let suppressed = db::suppressed_alerts(db, id, 25)
        .await?
        .into_iter()
        .map(|x| SuppressedRow {
            title: x.title,
            source: x.integration_name.unwrap_or(x.source),
            at: crate::time::date_time(x.at),
        })
        .collect();
    Ok(ServicePage {
        l: u.layout("services", s.name.clone()),
        policies: db::policies(db).await?,
        mapping: s.mapping().rows(),
        maintenance,
        suppressed,
        s,
        tab,
        triggered,
        incidents,
        integrations,
        base: st.engine.public_url.clone(),
        error,
    })
}

pub async fn activity(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    Ok(render(&service_page(&s, &u, id, "activity", None).await?))
}

pub async fn integrations(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    Ok(render(
        &service_page(&s, &u, id, "integrations", None).await?,
    ))
}

pub async fn settings(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    Ok(render(&service_page(&s, &u, id, "settings", None).await?))
}
