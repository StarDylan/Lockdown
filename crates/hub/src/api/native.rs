//! `POST /api/v2/alerts`: JSON or plain text, friendly field names and
//! errors a person can act on (api.md, V24).

use super::{ingest, is_new, lookup, KeyError, MAX_BODY};
use crate::engine::{Event, IngestError, Link};
use crate::model::{Action, Priority, Severity, Urgency};
use crate::web::AppState;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Map, Value};
use std::sync::Arc;

type St = State<Arc<AppState>>;

pub async fn with_header(
    State(s): St,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let key = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim())
        .map(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
                .unwrap_or(v)
        });
    handle(&s, key, body).await
}

pub async fn with_path(
    State(s): St,
    Path(key): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    handle(&s, Some(&key), body).await
}

fn error(status: StatusCode, msg: impl Into<String>, docs: String) -> Response {
    (
        status,
        Json(json!({ "ok": false, "error": msg.into(), "docs": docs })),
    )
        .into_response()
}

async fn handle(s: &AppState, key: Option<&str>, body: Result<Bytes, BytesRejection>) -> Response {
    let docs = format!("{}/integrations", s.engine.public_url);
    let (service, integration) = match lookup(s, key).await {
        Ok(x) => x,
        Err(KeyError::Missing) => {
            let msg = "send the integration key as \"Authorization: Bearer <key>\" or at the end of the URL";
            return error(StatusCode::UNAUTHORIZED, msg, docs);
        }
        Err(KeyError::Unknown) => {
            let msg = "that integration key isn't valid (it may have been deleted or rotated)";
            return error(StatusCode::FORBIDDEN, msg, docs);
        }
        Err(KeyError::Internal(e)) => {
            tracing::error!("integration lookup failed: {e:#}");
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "something went wrong in Lockdown",
                docs,
            );
        }
    };
    let docs = format!(
        "{}/services/{}/integrations",
        s.engine.public_url, service.id
    );
    let body = match body {
        Ok(b) => b,
        Err(_) => {
            let msg = format!("the body is over {} KiB", MAX_BODY / 1024);
            return error(StatusCode::PAYLOAD_TOO_LARGE, msg, docs);
        }
    };
    let ev = match parse(&body) {
        Ok(ev) => ev,
        Err(msg) => return error(StatusCode::BAD_REQUEST, msg, docs),
    };
    match ingest(s, &service, &integration, ev).await {
        Ok(r) => {
            let status = if is_new(&r) {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            (status, Json(answer(&s.engine, &r))).into_response()
        }
        Err(IngestError::Invalid(msg)) => error(StatusCode::BAD_REQUEST, msg, docs),
        Err(IngestError::Internal(_)) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "something went wrong in Lockdown",
            docs,
        ),
    }
}

/// The body of a successful answer (api.md).
pub fn answer(engine: &crate::engine::Engine, r: &crate::engine::IngestResult) -> Value {
    let mut v = json!({
        "ok": true,
        "result": r.result,
        "dedup": r.dedup,
        "alert": r.alert,
        "incident": r.incident,
        "incident_url": r.incident.map(|n| engine.incident_url(n)),
        "urgency": r.urgency,
        "priority": r.priority.map(|p| p.label()),
    });
    if let Some(why) = r.reason {
        v["reason"] = json!(why);
    }
    v
}

/// The first of these fields that's present.
fn field<'a>(o: &'a Map<String, Value>, names: &[&str]) -> Option<&'a Value> {
    names
        .iter()
        .find_map(|n| o.get(*n))
        .filter(|v| !v.is_null())
}

fn text(o: &Map<String, Value>, names: &[&str]) -> Result<Option<String>, String> {
    match field(o, names) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(Value::Number(n)) => Ok(Some(n.to_string())),
        Some(_) => Err(format!("{} must be text", names[0])),
    }
}

/// Parses a body: a JSON object, or plain text that becomes a trigger's title.
pub fn parse(body: &[u8]) -> Result<Event, String> {
    let raw = std::str::from_utf8(body).map_err(|_| "the body isn't UTF-8 text".to_string())?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(
            "the body is empty: send JSON like {\"title\": \"…\"}, or the title as plain text"
                .into(),
        );
    }
    if !trimmed.starts_with('{') {
        return Ok(Event::trigger(trimmed));
    }
    let v: Value =
        serde_json::from_str(trimmed).map_err(|e| format!("the body isn't valid JSON: {e}"))?;
    let o = v.as_object().ok_or("the body must be a JSON object")?;

    let action = match text(o, &["action", "event_action"])? {
        None => Action::Trigger,
        Some(a) => Action::parse(&a).ok_or_else(|| {
            format!("action must be \"trigger\", \"acknowledge\" or \"resolve\", not {a:?}")
        })?,
    };
    let urgency = match text(o, &["urgency"])? {
        None => None,
        Some(u) => Some(
            Urgency::parse(&u)
                .ok_or_else(|| format!("urgency must be \"high\" or \"low\", not {u:?}"))?,
        ),
    };
    let priority = match text(o, &["priority"])? {
        None => None,
        Some(p) => Some(
            Priority::parse(&p).ok_or_else(|| format!("priority must be P1 to P5, not {p:?}"))?,
        ),
    };
    let severity = match text(o, &["severity"])? {
        None => None,
        Some(x) => Some(Severity::parse(&x).ok_or_else(|| {
            format!("severity must be \"critical\", \"error\", \"warning\" or \"info\", not {x:?}")
        })?),
    };
    Ok(Event {
        action,
        dedup: text(o, &["dedup", "dedup_key", "key"])?,
        title: text(o, &["title", "summary", "message"])?,
        urgency,
        priority,
        severity,
        details: field(o, &["details"]).cloned().unwrap_or(Value::Null),
        links: links(field(o, &["links"]))?,
        source: text(o, &["source"])?,
    })
}

/// `["https://…"]` or `[{"href": "https://…", "text": "Panel"}]`.
pub fn links(v: Option<&Value>) -> Result<Vec<Link>, String> {
    let Some(v) = v else { return Ok(vec![]) };
    let items = v.as_array().ok_or("links must be a list")?;
    items
        .iter()
        .map(|l| match l {
            Value::String(href) => Ok(Link { href: href.clone(), text: None }),
            Value::Object(o) => {
                let href = o.get("href").and_then(Value::as_str).ok_or("each link needs an href")?;
                let text = o.get("text").and_then(Value::as_str).map(str::to_string);
                Ok(Link { href: href.into(), text })
            }
            _ => Err("each link must be a URL or {\"href\", \"text\"}".to_string()),
        })
        .filter(|l| !matches!(l, Ok(Link { href, .. }) if !(href.starts_with("http://") || href.starts_with("https://"))))
        .collect()
}
