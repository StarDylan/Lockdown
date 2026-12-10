//! `POST /v2/enqueue`: PagerDuty Events API v2 bodies, so Grafana's
//! PagerDuty contact point and other Events v2 senders work unchanged (V4).

use super::{ingest, lookup, native, KeyError};
use crate::engine::{Event, IngestError};
use crate::model::{Action, Severity};
use crate::web::AppState;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Map, Value};
use std::sync::Arc;

fn invalid(errors: Vec<String>) -> Response {
    let body = json!({ "status": "invalid event", "message": "Event object is invalid", "errors": errors });
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

pub async fn enqueue(
    State(s): State<Arc<AppState>>,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let Ok(body) = body else {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "status": "invalid event", "message": "Request too large" })),
        )
            .into_response();
    };
    let v: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => return invalid(vec![format!("the body isn't valid JSON: {e}")]),
    };
    let Some(o) = v.as_object() else {
        return invalid(vec!["the body must be a JSON object".into()]);
    };
    let key = o.get("routing_key").and_then(Value::as_str);
    let (service, integration) = match lookup(&s, key).await {
        Ok(x) => x,
        Err(KeyError::Missing) => return invalid(vec!["'routing_key' is missing or blank".into()]),
        Err(KeyError::Unknown) => {
            return invalid(vec![
                "'routing_key' isn't a valid Lockdown integration key".into()
            ])
        }
        Err(KeyError::Internal(e)) => {
            tracing::error!("integration lookup failed: {e:#}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "status": "error" })),
            )
                .into_response();
        }
    };
    let ev = match parse(o) {
        Ok(ev) => ev,
        Err(errors) => return invalid(errors),
    };
    match ingest(&s, &service, &integration, ev).await {
        Ok(r) => {
            let mut body =
                json!({ "status": "success", "message": "Event processed", "dedup_key": r.dedup });
            if let Some(n) = r.incident {
                body["incident"] = json!(n);
                body["incident_url"] = json!(s.engine.incident_url(n));
            }
            (StatusCode::ACCEPTED, Json(body)).into_response()
        }
        Err(IngestError::Invalid(msg)) => invalid(vec![msg]),
        Err(IngestError::Internal(_)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "status": "error" })),
        )
            .into_response(),
    }
}

fn str_of<'a>(o: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    o.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
}

/// Maps an Events v2 body onto an `Event` (the table in api.md).
pub fn parse(o: &Map<String, Value>) -> Result<Event, Vec<String>> {
    let mut errors = vec![];
    let action = match str_of(o, "event_action") {
        None => {
            errors.push("'event_action' is missing".to_string());
            Action::Trigger
        }
        Some(a) => Action::parse(a).unwrap_or_else(|| {
            errors.push(format!(
                "'event_action' must be trigger, acknowledge or resolve, not {a:?}"
            ));
            Action::Trigger
        }),
    };
    let empty = Map::new();
    let payload = o
        .get("payload")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut title = None;
    let mut severity = None;
    if action == Action::Trigger {
        title = str_of(payload, "summary").map(str::to_string);
        if title.is_none() {
            errors.push("'payload.summary' is missing".into());
        }
        severity = match str_of(payload, "severity") {
            None => None,
            Some(x) => Severity::parse(x).or_else(|| {
                errors.push(format!(
                    "'payload.severity' must be critical, error, warning or info, not {x:?}"
                ));
                None
            }),
        };
    }
    let mut links = native::links(o.get("links")).unwrap_or_else(|e| {
        errors.push(format!("'links': {e}"));
        vec![]
    });
    if let Some(u) = str_of(o, "client_url") {
        let text = str_of(o, "client").map(str::to_string);
        links
            .extend(native::links(Some(&json!([{ "href": u, "text": text }]))).unwrap_or_default());
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut details = Map::new();
    for k in ["component", "group", "class"] {
        if let Some(v) = payload.get(k).filter(|v| !v.is_null()) {
            details.insert(k.into(), v.clone());
        }
    }
    match payload.get("custom_details") {
        Some(Value::Object(m)) => details.extend(m.clone()),
        Some(v) if !v.is_null() => {
            details.insert("details".into(), v.clone());
        }
        _ => {}
    }
    Ok(Event {
        action,
        dedup: str_of(o, "dedup_key").map(str::to_string),
        title,
        urgency: None,
        priority: None,
        severity,
        details: if details.is_empty() {
            Value::Null
        } else {
            Value::Object(details)
        },
        links,
        source: str_of(payload, "source").map(str::to_string),
    })
}
