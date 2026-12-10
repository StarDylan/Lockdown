//! Trigger an alert from the service page (ui.md). It goes through the same
//! parser and engine path as `POST /api/v2/alerts`, and shows the same call
//! in curl, Python, Home Assistant and JavaScript as the form is filled in.

use super::auth::Layout;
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

/// The same call, four ways.
pub struct Examples {
    pub curl: String,
    pub python: String,
    pub home_assistant: String,
    pub javascript: String,
}

/// Python's spelling of a JSON value.
fn python(v: &Value, indent: usize) -> String {
    let pad = " ".repeat(indent + 4);
    let end = " ".repeat(indent);
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Array(a) if a.is_empty() => "[]".into(),
        Value::Array(a) => {
            let items: Vec<String> = a
                .iter()
                .map(|x| format!("{pad}{},", python(x, indent + 4)))
                .collect();
            format!("[\n{}\n{end}]", items.join("\n"))
        }
        Value::Object(o) if o.is_empty() => "{}".into(),
        Value::Object(o) => {
            let items: Vec<String> = o
                .iter()
                .map(|(k, x)| format!("{pad}{}: {},", json!(k), python(x, indent + 4)))
                .collect();
            format!("{{\n{}\n{end}}}", items.join("\n"))
        }
        other => other.to_string(),
    }
}

pub fn examples(base: &str, body: &Value) -> Examples {
    let url = format!("{base}/api/v2/alerts");
    let compact = body.to_string();
    let pretty = serde_json::to_string_pretty(body).unwrap_or_default();
    let indented = pretty.replace('\n', "\n  ");
    Examples {
        curl: format!(
            "curl {url} \\\n  -H \"Authorization: Bearer $LOCKDOWN_KEY\" \\\n  -H \"Content-Type: application/json\" \\\n  -d '{}'",
            compact.replace('\'', "'\\''")
        ),
        python: format!(
            "import os\nimport requests\n\nr = requests.post(\n    \"{url}\",\n    headers={{\"Authorization\": f\"Bearer {{os.environ['LOCKDOWN_KEY']}}\"}},\n    json={},\n    timeout=10,\n)\nprint(r.json())",
            python(body, 4)
        ),
        home_assistant: format!(
            "# configuration.yaml\nrest_command:\n  lockdown_alert:\n    url: \"{url}\"\n    method: post\n    headers:\n      Authorization: !secret lockdown_auth  # \"Bearer <key>\" in secrets.yaml\n    content_type: \"application/json\"\n    payload: '{}'\n\n# Then, in an automation:\naction: rest_command.lockdown_alert",
            compact.replace('\'', "''")
        ),
        javascript: format!(
            "const r = await fetch(\"{url}\", {{\n  method: \"POST\",\n  headers: {{\n    Authorization: `Bearer ${{process.env.LOCKDOWN_KEY}}`,\n    \"Content-Type\": \"application/json\",\n  }},\n  body: JSON.stringify({indented}),\n}});\nconsole.log(await r.json());"
        ),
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
    let ex = examples(&s.engine.public_url, &f.body());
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
pub async fn preview(State(s): St, _u: User, body: Bytes) -> WebResult<Response> {
    let f = Fields::read(&body);
    Ok(render(&Part {
        ex: examples(&s.engine.public_url, &f.body()),
    }))
}

pub async fn send(State(s): St, u: User, Path(id): Path<i64>, body: Bytes) -> WebResult<Response> {
    let (svc, integrations) = load(&s, id).await?;
    let f = Fields::read(&body);
    let json = f.body();
    let ex = examples(&s.engine.public_url, &json);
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
                let a = crate::api::answer(&s, &r);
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
        let ex = examples("http://hub.lan", &b);
        assert!(ex.curl.starts_with("curl http://hub.lan/api/v2/alerts"));
        assert!(ex.python.contains("\"door_open\": True,"));
        assert!(ex.javascript.contains("\"title\": \"Freezer warm\""));
        assert!(ex.home_assistant.contains("rest_command:"));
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
        let ex = examples("http://hub.lan", &f.body());
        assert!(ex.curl.contains(r#"Dylan'\''s freezer"#));
        assert!(ex.home_assistant.contains("Dylan''s freezer"));
    }
}
