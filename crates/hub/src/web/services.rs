//! Services (ui.md): the list, and each service's Activity, Incidents,
//! Integrations and Settings tabs. Only admins change setup.

use super::auth::Layout;
use super::view::{IncidentRow, IntegrationRow};
use super::{not_found, render, St, User, WebResult};
use crate::db::{self, Service};
use crate::model::{Severity, Urgency};
use crate::time::{ago, relative};
use askama::Template;
use axum::extract::{Path, State};
use axum::response::Response;

pub struct ServiceRow {
    pub s: Service,
    pub triggered: i64,
    pub acknowledged: i64,
    pub integrations: usize,
    /// "3 h ago", or empty if it never had one.
    pub last_incident: String,
}

#[derive(Template)]
#[template(path = "services.html")]
struct ListPage {
    l: Layout,
    rows: Vec<ServiceRow>,
}

pub async fn list(State(s): St, u: User) -> WebResult<Response> {
    let db = &s.engine.db;
    let now = s.engine.now();
    let open = db::open_by_service(db).await?;
    let ints = db::integrations(db, None).await?;
    let mut rows = vec![];
    for svc in db::services(db).await? {
        let (_, triggered, acknowledged) = open
            .iter()
            .copied()
            .find(|o| o.0 == svc.id)
            .unwrap_or_default();
        let last = db::service_incidents(db, svc.id, 1).await?;
        rows.push(ServiceRow {
            integrations: ints.iter().filter(|i| i.service_id == svc.id).count(),
            last_incident: last
                .first()
                .map(|i| ago(i.created_at, now))
                .unwrap_or_default(),
            s: svc,
            triggered,
            acknowledged,
        });
    }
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
    /// Open incidents on Activity; the latest of any status on Incidents.
    pub incidents: Vec<IncidentRow>,
    pub integrations: Vec<IntegrationRow>,
    pub base: String,
    pub error: Option<String>,
    pub policies: Vec<db::Policy>,
    pub levels: [Urgency; 3],
    /// The fixed severity mapping, shown read-only (V44): severity and level.
    pub mapping: Vec<(&'static str, Urgency)>,
    /// Who the first layer of its policy tells: "Dylan, Sam".
    pub first_told: String,
    /// The window covering it now, and "ends in 35 min".
    pub maintenance: Option<(i64, String)>,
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
    let found = db::service_incidents(db, id, 100).await?;
    let found: Vec<db::Incident> = match tab {
        "incidents" => found,
        _ => found.into_iter().filter(|i| i.is_open()).collect(),
    };
    let incidents = IncidentRow::many(db, &found, now).await?;
    let triggered = db::open_by_service(db)
        .await?
        .into_iter()
        .find(|o| o.0 == id)
        .map_or(0, |o| o.1);
    let integrations = db::integrations(db, Some(id))
        .await?
        .iter()
        .map(|i| IntegrationRow::new(i, &s.name, now))
        .collect();
    let maintenance = db::service_windows(db, id, now)
        .await?
        .into_iter()
        .find(|w| w.is_active(now))
        .map(|w| (w.id, format!("ends {}", relative(w.end_at, now))));
    let first_told = match s.policy_id {
        Some(p) => db::layers(db, p)
            .await?
            .first()
            .map(|l| l.targets())
            .unwrap_or_default(),
        None => String::new(),
    };
    let mapping = [
        Severity::Critical,
        Severity::Error,
        Severity::Warning,
        Severity::Info,
    ]
    .map(|v| (v.as_str(), v.urgency()))
    .to_vec();
    Ok(ServicePage {
        l: u.layout("services", s.name.clone()),
        policies: db::policies(db).await?,
        levels: Urgency::ALL,
        mapping,
        first_told,
        maintenance,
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

pub async fn incidents(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    Ok(render(&service_page(&s, &u, id, "incidents", None).await?))
}

pub async fn integrations(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    Ok(render(
        &service_page(&s, &u, id, "integrations", None).await?,
    ))
}

pub async fn settings(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    Ok(render(&service_page(&s, &u, id, "settings", None).await?))
}
