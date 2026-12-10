//! Services (ui.md): the list, and each service's Activity, Integrations
//! and Settings tabs. Only admins change setup.

use super::auth::Layout;
use super::view::{IncidentRow, IntegrationRow};
use super::{bad_request, not_found, render, St, User, WebResult};
use crate::db::{self, Service, ServiceFields};
use crate::model::Urgency;
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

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
    Ok(ServicePage {
        l: u.layout("services", s.name.clone()),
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

#[derive(Deserialize)]
pub struct ServiceForm {
    name: String,
    #[serde(default)]
    description: String,
    default_urgency: String,
    #[serde(default)]
    group_window_min: String,
}

impl ServiceForm {
    fn fields(&self) -> Result<ServiceFields, String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err("The name must be 1 to 80 characters.".into());
        }
        let window = match self.group_window_min.trim() {
            "" => 0,
            w => w
                .parse::<i64>()
                .ok()
                .filter(|w| (0..=1440).contains(w))
                .ok_or("The grouping window is 0 to 1440 minutes.")?,
        };
        Ok(ServiceFields {
            name: name.into(),
            description: self.description.trim().chars().take(500).collect(),
            default_urgency: Urgency::parse(&self.default_urgency).unwrap_or(Urgency::High),
            group_window_min: window,
        })
    }
}

#[derive(Template)]
#[template(path = "service_new.html")]
struct NewPage {
    l: Layout,
    error: Option<String>,
}

pub async fn new_form(u: User) -> WebResult<Response> {
    u.require_admin()?;
    Ok(render(&NewPage {
        l: u.layout("services", "New service"),
        error: None,
    }))
}

pub async fn create(State(s): St, u: User, Form(f): Form<ServiceForm>) -> WebResult<Response> {
    u.require_admin()?;
    let fields = match f.fields() {
        Ok(x) => x,
        Err(e) => {
            return Ok(render(&NewPage {
                l: u.layout("services", "New service"),
                error: Some(e),
            }))
        }
    };
    let db = &s.engine.db;
    if db::service_by_name(db, &fields.name).await?.is_some() {
        let error = Some(format!("There's already a service called {}.", fields.name));
        return Ok(render(&NewPage {
            l: u.layout("services", "New service"),
            error,
        }));
    }
    let now = s.engine.now();
    let id = db::create_service(db, &fields, now).await?;
    db::audit(
        db,
        now,
        Some(u.person.id),
        "service",
        &id.to_string(),
        &serde_json::json!({ "created": fields.name }),
    )
    .await?;
    Ok(Redirect::to(&format!("/services/{id}/integrations")).into_response())
}

pub async fn save(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    Form(f): Form<ServiceForm>,
) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    let fields = match f.fields() {
        Ok(x) => x,
        Err(e) => {
            return Ok(render(
                &service_page(&s, &u, id, "settings", Some(e)).await?,
            ))
        }
    };
    if db::service_by_name(db, &fields.name)
        .await?
        .is_some_and(|x| x.id != id)
    {
        let e = format!("There's already a service called {}.", fields.name);
        return Ok(render(
            &service_page(&s, &u, id, "settings", Some(e)).await?,
        ));
    }
    db::service(db, id)
        .await?
        .ok_or_else(|| bad_request("There's no such service."))?;
    db::update_service(db, id, &fields).await?;
    let change = serde_json::json!({ "name": fields.name, "default_urgency": fields.default_urgency, "group_window_min": fields.group_window_min });
    db::audit(
        db,
        s.engine.now(),
        Some(u.person.id),
        "service",
        &id.to_string(),
        &change,
    )
    .await?;
    Ok(Redirect::to(&format!("/services/{id}/settings")).into_response())
}

/// Send a test alert: opens a low-urgency incident on the service, so
/// everyone can see what one looks like.
pub async fn test_alert(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    let svc = db::service(&s.engine.db, id)
        .await?
        .ok_or_else(|| not_found("such service"))?;
    let m = crate::engine::Manual {
        title: format!("Test alert from {}", u.person.name),
        urgency: Urgency::Low,
        priority: None,
        drill: false,
    };
    let n = s.engine.open_manual(&svc, &u.actor(), m).await?;
    Ok(Redirect::to(&format!("/incidents/{n}")).into_response())
}
