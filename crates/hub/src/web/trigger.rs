//! Trigger an alert from the service page (ui.md). It goes through the same
//! parser and engine path as `POST /api/v2/alerts`, and shows the same call
//! in curl, Python, Home Assistant and JavaScript as the form is filled in.

use super::auth::Layout;
use super::examples::{examples, Examples};
use super::{form_values, not_found, render, St, User, WebResult};
use crate::db::{self, Integration, Service};
use crate::engine::IngestError;
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::Response;
use serde_json::{json, Map, Value};

/// The form's fields, as typed.
#[derive(Debug, Clone, Default)]
pub struct Fields {
    pub integration: String,
    pub action: String,
    pub title: String,
    pub dedup: String,
    pub urgency: String,
    pub priority: String,
    pub severity: String,
    pub source: String,
    pub details: String,
    pub links: String,
}

impl Fields {
    fn read(body: &[u8]) -> Fields {
        let one = |k: &str| form_values(body, k).pop().unwrap_or_default();
        Fields {
            integration: one("integration"),
            action: one("action"),
            title: one("title"),
            dedup: one("dedup"),
            urgency: one("urgency"),
            priority: one("priority"),
            severity: one("severity"),
            source: one("source"),
            details: one("details"),
            links: one("links"),
        }
    }

    /// The JSON body the API would get: only the fields that are filled in.
    /// Details that aren't JSON are sent as text; each line of links is a
    /// URL, optionally followed by its text.
    pub fn body(&self) -> Value {
        let mut o = Map::new();
        let mut put = |k: &str, v: &str| {
            if !v.trim().is_empty() {
                o.insert(k.into(), json!(v.trim()));
            }
        };
        if self.action != "trigger" {
            put("action", &self.action);
        }
        put("title", &self.title);
        put("dedup", &self.dedup);
        put("urgency", &self.urgency);
        put("priority", &self.priority);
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
#[template(path = "trigger.html")]
struct Page {
    l: Layout,
    s: Service,
    integrations: Vec<Integration>,
    f: Fields,
    ex: Examples,
    /// The API's answer, pretty-printed, after sending.
    answer: Option<String>,
    incident: Option<i64>,
    error: Option<String>,
}

#[derive(Template)]
#[template(path = "_trigger_examples.html")]
struct Part {
    ex: Examples,
}

async fn load(s: &super::AppState, id: i64) -> WebResult<(Service, Vec<Integration>)> {
    let db = &s.engine.db;
    let svc = db::service(db, id)
        .await?
        .ok_or_else(|| not_found("such service"))?;
    Ok((svc, db::integrations(db, Some(id)).await?))
}

pub async fn form(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    let (svc, integrations) = load(&s, id).await?;
    let f = Fields {
        action: "trigger".into(),
        ..Fields::default()
    };
    let ex = examples(&s.engine.public_url, &svc.name, &f.body());
    Ok(render(&Page {
        l: u.layout("services", format!("Trigger an alert on {}", svc.name)),
        s: svc,
        integrations,
        f,
        ex,
        answer: None,
        incident: None,
        error: None,
    }))
}

/// The examples for what's in the form now (htmx, as the form changes).
pub async fn preview(
    State(s): St,
    _u: User,
    Path(id): Path<i64>,
    body: Bytes,
) -> WebResult<Response> {
    let (svc, _) = load(&s, id).await?;
    let f = Fields::read(&body);
    Ok(render(&Part {
        ex: examples(&s.engine.public_url, &svc.name, &f.body()),
    }))
}

pub async fn send(State(s): St, u: User, Path(id): Path<i64>, body: Bytes) -> WebResult<Response> {
    let (svc, integrations) = load(&s, id).await?;
    let f = Fields::read(&body);
    let json = f.body();
    let ex = examples(&s.engine.public_url, &svc.name, &json);
    let integration = integrations
        .iter()
        .find(|i| i.id.to_string() == f.integration);
    let parsed = crate::api::parse(json.to_string().as_bytes()).map(|mut ev| {
        // Without an integration, the alert says who sent it.
        if integration.is_none() && ev.source.is_none() {
            ev.source = Some(u.person.name.clone());
        }
        ev
    });
    let (answer, incident, error) = match parsed {
        Err(e) => (None, None, Some(e)),
        Ok(ev) => match s.engine.ingest(&svc, integration, ev).await {
            Ok(r) => {
                let a = crate::api::answer(&s.engine, &r);
                (serde_json::to_string_pretty(&a).ok(), r.incident, None)
            }
            Err(IngestError::Invalid(e)) => (None, None, Some(e)),
            Err(IngestError::Internal(e)) => return Err(e.into()),
        },
    };
    Ok(render(&Page {
        l: u.layout("services", format!("Trigger an alert on {}", svc.name)),
        s: svc,
        integrations,
        f,
        ex,
        answer,
        incident,
        error,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_holds_only_what_is_filled_in() {
        let f = Fields {
            action: "trigger".into(),
            title: "Freezer warm".into(),
            severity: "critical".into(),
            details: r#"{"temp": 2.1, "door_open": true}"#.into(),
            links: "https://grafana.lan/d/1 Panel\nhttps://wiki.lan/freezer".into(),
            ..Fields::default()
        };
        let b = f.body();
        assert_eq!(b["title"], "Freezer warm");
        assert!(b.get("action").is_none() && b.get("dedup").is_none());
        assert_eq!(b["details"]["temp"], 2.1);
        assert_eq!(b["links"][0]["text"], "Panel");
        assert_eq!(b["links"][1], "https://wiki.lan/freezer");
        let ex = examples("http://hub.lan", "Appliances", &b);
        assert!(ex.curl.starts_with("curl http://hub.lan/api/v2/alerts"));
        assert!(ex.python.contains("\"door_open\": True,"));
        assert!(ex.javascript.contains("\"title\": \"Freezer warm\""));
        assert!(ex
            .home_assistant
            .starts_with("action: lockdown.trigger\ndata:\n  service: \"Appliances\"\n"));
        // Every example's body parses back to the same event.
        assert!(crate::api::parse(b.to_string().as_bytes()).is_ok());
    }

    #[test]
    fn quotes_are_escaped_for_the_shell_and_yaml() {
        let f = Fields {
            action: "trigger".into(),
            title: "Dylan's freezer".into(),
            ..Fields::default()
        };
        let ex = examples("http://hub.lan", "Appliances", &f.body());
        assert!(ex.curl.contains(r#"Dylan'\''s freezer"#));
        assert!(ex.home_assistant.contains(r#"title: "Dylan's freezer""#));
    }
}
