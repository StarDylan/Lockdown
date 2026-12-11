//! New incident (ui.md, V49): one friendly form for opening an incident by
//! hand, with the trigger API's extra fields and the same call as code
//! under "Advanced". Filled in only up to the urgency, it simply opens an
//! incident; with any advanced field, it goes through the same parser and
//! engine path as `POST /api/v2/alerts`, so grouping, dedup and maintenance
//! windows apply as they would to a script.

use super::auth::Layout;
use super::examples::{examples, Examples};
use super::{bad_request, form_values, render, St, User, WebResult};
use crate::db::{self, Integration, Service};
use crate::engine::{IngestError, Manual};
use crate::model::Urgency;
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::{json, Map, Value};

/// The form's fields, as typed.
#[derive(Debug, Clone, Default)]
pub struct Fields {
    pub service: String,
    pub title: String,
    pub urgency: String,
    pub integration: String,
    pub action: String,
    pub dedup: String,
    pub severity: String,
    pub source: String,
    pub details: String,
    pub links: String,
}

impl Fields {
    fn read(body: &[u8]) -> Fields {
        let one = |k: &str| form_values(body, k).pop().unwrap_or_default();
        Fields {
            service: one("service"),
            title: one("title"),
            urgency: one("urgency"),
            integration: one("integration"),
            action: one("action"),
            dedup: one("dedup"),
            severity: one("severity"),
            source: one("source"),
            details: one("details"),
            links: one("links"),
        }
    }

    /// Nothing under Advanced is filled in: a person opening an incident.
    pub fn is_simple(&self) -> bool {
        let action = self.action.as_str();
        self.integration.is_empty()
            && (action.is_empty() || action == "trigger")
            && [
                &self.dedup,
                &self.severity,
                &self.source,
                &self.details,
                &self.links,
            ]
            .iter()
            .all(|v| v.trim().is_empty())
    }

    /// The JSON body the API would get: only the fields that are filled in.
    /// A severity decides the urgency itself, so the picked urgency is left
    /// out then. Details that aren't JSON are sent as text; each line of
    /// links is a URL, optionally followed by its text.
    pub fn body(&self) -> Value {
        let mut o = Map::new();
        let mut put = |k: &str, v: &str| {
            if !v.trim().is_empty() {
                o.insert(k.into(), json!(v.trim()));
            }
        };
        if !self.action.is_empty() && self.action != "trigger" {
            put("action", &self.action);
        }
        put("title", &self.title);
        put("dedup", &self.dedup);
        if self.severity.trim().is_empty() {
            put("urgency", &self.urgency);
        }
        put("severity", &self.severity);
        put("source", &self.source);
        let details = self.details.trim();
        if !details.is_empty() {
            let v = serde_json::from_str(details).unwrap_or_else(|_| json!(details));
            o.insert("details".into(), v);
        }
        let links: Vec<Value> = self
            .links
            .lines()
            .filter_map(|l| {
                let (href, text) = l
                    .trim()
                    .split_once(char::is_whitespace)
                    .unwrap_or((l.trim(), ""));
                match (href, text.trim()) {
                    ("", _) => None,
                    (h, "") => Some(json!(h)),
                    (h, t) => Some(json!({ "href": h, "text": t })),
                }
            })
            .collect();
        if !links.is_empty() {
            o.insert("links".into(), Value::Array(links));
        }
        Value::Object(o)
    }
}

#[derive(Template)]
#[template(path = "incident_new.html")]
struct Page {
    l: Layout,
    services: Vec<Service>,
    integrations: Vec<(Integration, String)>,
    levels: [Urgency; 3],
    f: Fields,
    ex: Examples,
    /// The API's answer, pretty-printed, when sending didn't open an incident.
    answer: Option<String>,
    error: Option<String>,
    /// Advanced starts open when it was used.
    advanced: bool,
}

#[derive(Template)]
#[template(path = "_trigger_examples.html")]
struct Part {
    ex: Examples,
}

#[derive(Deserialize)]
pub struct NewQuery {
    service: Option<i64>,
}

/// The chosen service, or the first one.
fn pick<'a>(services: &'a [Service], id: &str) -> Option<&'a Service> {
    services
        .iter()
        .find(|s| s.id.to_string() == id)
        .or(services.first())
}

async fn show(
    s: &super::AppState,
    u: &User,
    f: Fields,
    answer: Option<String>,
    error: Option<String>,
) -> WebResult<Response> {
    let db = &s.engine.db;
    let services = db::services(db).await?;
    let mut integrations = vec![];
    for i in db::integrations(db, None).await? {
        let svc = services.iter().find(|s| s.id == i.service_id);
        let name = svc.map(|s| s.name.clone()).unwrap_or_default();
        integrations.push((i, name));
    }
    let name = pick(&services, &f.service).map(|s| s.name.clone());
    let ex = examples(&s.engine.public_url, &name.unwrap_or_default(), &f.body());
    Ok(render(&Page {
        l: u.layout("incidents", "New incident"),
        advanced: !f.is_simple() || answer.is_some(),
        services,
        integrations,
        levels: Urgency::ALL,
        f,
        ex,
        answer,
        error,
    }))
}

pub async fn form(State(s): St, u: User, Query(q): Query<NewQuery>) -> WebResult<Response> {
    let services = db::services(&s.engine.db).await?;
    let svc = pick(
        &services,
        &q.service.map(|i| i.to_string()).unwrap_or_default(),
    );
    let f = Fields {
        service: svc.map(|s| s.id.to_string()).unwrap_or_default(),
        urgency: svc
            .map(|s| s.urgency())
            .unwrap_or(Urgency::Urgent)
            .as_str()
            .into(),
        action: "trigger".into(),
        ..Fields::default()
    };
    show(&s, &u, f, None, None).await
}

/// The examples for what's in the form now (htmx, as the form changes).
pub async fn preview(State(s): St, _u: User, body: Bytes) -> WebResult<Response> {
    let f = Fields::read(&body);
    let services = db::services(&s.engine.db).await?;
    let name = pick(&services, &f.service).map(|s| s.name.clone());
    Ok(render(&Part {
        ex: examples(&s.engine.public_url, &name.unwrap_or_default(), &f.body()),
    }))
}

pub async fn send(State(s): St, u: User, body: Bytes) -> WebResult<Response> {
    let f = Fields::read(&body);
    let db = &s.engine.db;
    let Some(svc) = db::service(db, f.service.parse().unwrap_or(0)).await? else {
        return show(&s, &u, f, None, Some("Pick a service.".into())).await;
    };
    if f.is_simple() {
        let m = Manual {
            title: f.title.clone(),
            urgency: Urgency::parse(&f.urgency).unwrap_or(svc.urgency()),
        };
        return match s.engine.open_manual(&svc, &u.actor(), m).await {
            Ok(n) => Ok(Redirect::to(&format!("/incidents/{n}")).into_response()),
            Err(e) => show(&s, &u, f, None, Some(e.to_string())).await,
        };
    }
    let integrations = db::integrations(db, Some(svc.id)).await?;
    let integration = match f.integration.as_str() {
        "" => None,
        id => Some(
            integrations
                .iter()
                .find(|i| i.id.to_string() == id)
                .ok_or_else(|| bad_request("That integration belongs to another service."))?,
        ),
    };
    let parsed = crate::api::parse(f.body().to_string().as_bytes()).map(|mut ev| {
        // Without an integration, the alert says who sent it.
        if integration.is_none() && ev.source.is_none() {
            ev.source = Some(u.person.name.clone());
        }
        ev
    });
    let ev = match parsed {
        Ok(ev) => ev,
        Err(e) => return show(&s, &u, f, None, Some(e)).await,
    };
    match s.engine.ingest(&svc, integration, ev).await {
        Ok(r) if r.incident.is_some() && (f.action.is_empty() || f.action == "trigger") => {
            let n = r.incident.unwrap_or_default();
            Ok(Redirect::to(&format!("/incidents/{n}")).into_response())
        }
        Ok(r) => {
            let a = serde_json::to_string_pretty(&crate::api::answer(&s.engine, &r)).ok();
            show(&s, &u, f, a, None).await
        }
        Err(IngestError::Invalid(e)) => show(&s, &u, f, None, Some(e)).await,
        Err(IngestError::Internal(e)) => Err(e.into()),
    }
}

/// The old "Trigger an alert" address, from bookmarks.
pub async fn old(Path(id): Path<i64>) -> Response {
    Redirect::to(&format!("/incidents/new?service={id}")).into_response()
}

#[cfg(test)]
mod tests;
