//! Creating a service and saving its settings: urgency, grouping, the
//! escalation policy, timing and the severity mapping (admins only).

use super::auth::Layout;
use super::services::service_page;
use super::{bad_request, form_values, render, St, User, WebResult};
use crate::db::{self, Policy, ServiceFields};
use crate::model::{Mapped, Priority, Urgency, SEVERITIES};
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};

/// Reads the service form. Fields the form doesn't send keep `base`'s values.
fn parse(body: &[u8], base: ServiceFields) -> Result<ServiceFields, String> {
    let one = |k: &str| form_values(body, k).pop();
    let name = one("name").unwrap_or_default().trim().to_string();
    if name.is_empty() || name.chars().count() > 80 {
        return Err("The name must be 1 to 80 characters.".into());
    }
    let minutes = |k: &str, label: &str, now: i64| -> Result<i64, String> {
        match one(k).as_deref().map(str::trim) {
            None => Ok(now),
            Some("") => Ok(0),
            Some(v) => v
                .parse::<i64>()
                .ok()
                .filter(|m| (0..=1440).contains(m))
                .ok_or(format!("{label} is 0 to 1440 minutes.")),
        }
    };
    let mut mapping = base.mapping;
    for (i, sev) in SEVERITIES.iter().enumerate() {
        if let Some(u) = one(&format!("map_{}_urgency", sev.as_str()))
            .as_deref()
            .and_then(Urgency::parse)
        {
            let p = one(&format!("map_{}_priority", sev.as_str())).unwrap_or_default();
            mapping.0[i] = Mapped {
                urgency: u,
                priority: Priority::parse(&p),
            };
        }
    }
    Ok(ServiceFields {
        description: one("description")
            .unwrap_or_default()
            .trim()
            .chars()
            .take(500)
            .collect(),
        default_urgency: one("default_urgency")
            .as_deref()
            .and_then(Urgency::parse)
            .unwrap_or(base.default_urgency),
        group_window_min: minutes(
            "group_window_min",
            "The grouping window",
            base.group_window_min,
        )?,
        policy_id: match one("policy_id") {
            Some(p) => p.parse().ok(),
            None => base.policy_id,
        },
        trigger_delay_min: minutes(
            "trigger_delay_min",
            "The trigger delay",
            base.trigger_delay_min,
        )?,
        ack_timeout_min: minutes("ack_timeout_min", "The ack timeout", base.ack_timeout_min)?,
        auto_resolve_min: minutes("auto_resolve_min", "Auto-resolve", base.auto_resolve_min)?,
        mapping,
        name,
    })
}

#[derive(Template)]
#[template(path = "service_new.html")]
struct NewPage {
    l: Layout,
    f: ServiceFields,
    policies: Vec<Policy>,
    error: Option<String>,
}

async fn new_page(s: &super::AppState, u: &User, error: Option<String>) -> WebResult<Response> {
    Ok(render(&NewPage {
        l: u.layout("services", "New service"),
        f: ServiceFields::named(""),
        policies: db::policies(&s.engine.db).await?,
        error,
    }))
}

pub async fn new_form(State(s): St, u: User) -> WebResult<Response> {
    u.require_admin()?;
    new_page(&s, &u, None).await
}

pub async fn create(State(s): St, u: User, body: Bytes) -> WebResult<Response> {
    u.require_admin()?;
    let fields = match parse(&body, ServiceFields::named("")) {
        Ok(x) => x,
        Err(e) => return new_page(&s, &u, Some(e)).await,
    };
    let db = &s.engine.db;
    if db::service_by_name(db, &fields.name).await?.is_some() {
        return new_page(
            &s,
            &u,
            Some(format!("There's already a service called {}.", fields.name)),
        )
        .await;
    }
    let now = s.engine.now();
    let id = db::create_service(db, &fields, now).await?;
    let change = serde_json::json!({ "created": fields.name });
    db::audit(
        db,
        now,
        Some(u.person.id),
        "service",
        &id.to_string(),
        &change,
    )
    .await?;
    Ok(Redirect::to(&format!("/services/{id}/integrations")).into_response())
}

pub async fn save(State(s): St, u: User, Path(id): Path<i64>, body: Bytes) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    let svc = db::service(db, id)
        .await?
        .ok_or_else(|| bad_request("There's no such service."))?;
    let fields = match parse(&body, svc.fields()) {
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
    db::update_service(db, id, &fields).await?;
    let change = serde_json::json!({
        "name": fields.name,
        "default_urgency": fields.default_urgency,
        "group_window_min": fields.group_window_min,
        "policy_id": fields.policy_id,
        "trigger_delay_min": fields.trigger_delay_min,
        "ack_timeout_min": fields.ack_timeout_min,
        "auto_resolve_min": fields.auto_resolve_min,
        "severity_map": fields.mapping.to_db(),
    });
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
