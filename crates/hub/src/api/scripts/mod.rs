//! The scripts API (api.md § Scripts API): reading and acting on incidents
//! with a personal token (`ldk_…`), as the person who made it. Like the
//! pages, it never changes setup.

mod shape;

use crate::db::{self, IncidentFilter, Person};
use crate::engine::Actor;
use crate::model::{Status, Urgency};
use crate::web::AppState;
use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use shape::{incident_json, many_json};
use std::sync::Arc;

#[cfg(test)]
mod tests;

type St = State<Arc<AppState>>;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/v2/me", get(me))
        .route("/api/v2/services", get(services))
        .route("/api/v2/incidents", get(list))
        .route("/api/v2/incidents/{n}", get(one))
        .route("/api/v2/incidents/{n}/{action}", post(act))
}

pub(super) fn error(s: &AppState, status: StatusCode, msg: impl Into<String>) -> Response {
    let docs = format!("{}/people", s.engine.public_url);
    (
        status,
        Json(json!({ "ok": false, "error": msg.into(), "docs": docs })),
    )
        .into_response()
}

fn internal(s: &AppState, e: anyhow::Error) -> Response {
    tracing::error!("scripts API: {e:#}");
    error(
        s,
        StatusCode::INTERNAL_SERVER_ERROR,
        "something went wrong in the hub; its log has the details",
    )
}

/// The person behind the request's `Authorization: Bearer ldk_…`.
async fn who(s: &AppState, headers: &HeaderMap) -> Result<Person, Response> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .map(str::trim)
        .filter(|t| !t.is_empty());
    let Some(token) = token else {
        let msg = "send a personal API token as \"Authorization: Bearer <token>\"; make one on your page under People";
        return Err(error(s, StatusCode::UNAUTHORIZED, msg));
    };
    match db::api_token_person(&s.engine.db, token, s.engine.now()).await {
        Ok(Some(p)) => Ok(p),
        Ok(None) => Err(error(
            s,
            StatusCode::UNAUTHORIZED,
            "that token isn't one the hub knows; it may have been revoked",
        )),
        Err(e) => Err(internal(s, e)),
    }
}

async fn me(State(s): St, headers: HeaderMap) -> Response {
    match who(&s, &headers).await {
        Ok(p) => Json(json!({"id": p.id, "name": p.name, "is_admin": p.is_admin})).into_response(),
        Err(r) => r,
    }
}

async fn services(State(s): St, headers: HeaderMap) -> Response {
    if let Err(r) = who(&s, &headers).await {
        return r;
    }
    match db::services(&s.engine.db).await {
        Ok(all) => Json(json!({
            "services": all.iter().map(|v| json!({
                "id": v.id, "name": v.name, "description": v.description,
                "escalation_policy": v.policy_name,
            })).collect::<Vec<_>>()
        }))
        .into_response(),
        Err(e) => internal(&s, e),
    }
}

#[derive(Deserialize, Default)]
struct ListQuery {
    /// Comma-separated statuses, or `any`. Open ones by default.
    status: Option<String>,
    urgency: Option<String>,
    service: Option<i64>,
    /// `true`: only incidents assigned to the token's person.
    #[serde(default)]
    mine: bool,
    limit: Option<i64>,
}

fn filter(q: &ListQuery, me: i64) -> Result<IncidentFilter, String> {
    let statuses = match q.status.as_deref().map(str::trim) {
        None | Some("") | Some("open") => vec![Status::Triggered, Status::Acknowledged],
        Some("any") => vec![],
        Some(list) => list
            .split(',')
            .map(|w| {
                Status::parse(w.trim()).ok_or(format!(
                    "status {:?} isn't triggered, acknowledged, resolved, open or any",
                    w.trim()
                ))
            })
            .collect::<Result<_, _>>()?,
    };
    let urgency = match q.urgency.as_deref() {
        None | Some("") => None,
        Some(u) => Some(Urgency::parse(u).ok_or(format!("urgency {u:?} isn't high or low"))?),
    };
    Ok(IncidentFilter {
        statuses,
        urgency,
        service: q.service,
        assigned_to: q.mine.then_some(me),
        limit: q.limit.unwrap_or(25).clamp(1, 100),
        ..IncidentFilter::default()
    })
}

async fn list(
    State(s): St,
    headers: HeaderMap,
    q: Result<Query<ListQuery>, QueryRejection>,
) -> Response {
    let me = match who(&s, &headers).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    let Ok(Query(q)) = q else {
        return error(&s, StatusCode::BAD_REQUEST, "the query string didn't make sense: service and limit are numbers, mine is true or false");
    };
    let f = match filter(&q, me.id) {
        Ok(f) => f,
        Err(msg) => return error(&s, StatusCode::BAD_REQUEST, msg),
    };
    match many_json(&s, &f).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => internal(&s, e),
    }
}

async fn one(State(s): St, headers: HeaderMap, Path(n): Path<i64>) -> Response {
    if let Err(r) = who(&s, &headers).await {
        return r;
    }
    match incident_json(&s, n, true).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => error(
            &s,
            StatusCode::NOT_FOUND,
            format!("there's no incident #{n}"),
        ),
        Err(e) => internal(&s, e),
    }
}

/// The optional JSON body of an action.
#[derive(Deserialize, Default)]
struct ActBody {
    #[serde(default)]
    note: String,
    /// For `snooze`.
    minutes: Option<i64>,
}

const ACTIONS: &str = "acknowledge, unacknowledge, resolve, escalate, snooze or notes";

async fn act(
    State(s): St,
    headers: HeaderMap,
    Path((n, action)): Path<(i64, String)>,
    body: Bytes,
) -> Response {
    let by = match who(&s, &headers).await {
        Ok(p) => Actor::Person(p),
        Err(r) => return r,
    };
    let body: ActBody = match body.iter().all(u8::is_ascii_whitespace) {
        true => ActBody::default(),
        false => match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(e) => {
                return error(
                    &s,
                    StatusCode::BAD_REQUEST,
                    format!("the body isn't the JSON expected: {e}"),
                )
            }
        },
    };
    let before = match db::incident(&s.engine.db, n).await {
        Ok(Some(i)) => i,
        Ok(None) => {
            return error(
                &s,
                StatusCode::NOT_FOUND,
                format!("there's no incident #{n}"),
            )
        }
        Err(e) => return internal(&s, e),
    };
    let e = &s.engine;
    let note = body.note.trim();
    let r = match action.as_str() {
        "acknowledge" => e.acknowledge(&[n], &by, note).await,
        "unacknowledge" => e.unacknowledge(&[n], &by, note).await,
        "resolve" => e.resolve(&[n], &by, note).await,
        "escalate" => e.escalate(&[n], &by, note).await,
        "snooze" => match body.minutes {
            Some(m) => e.snooze(&[n], &by, m, note).await,
            None => {
                return error(
                    &s,
                    StatusCode::BAD_REQUEST,
                    "send \"minutes\" to snooze for",
                )
            }
        },
        "notes" => e.add_note(n, &by, note).await.map(|_| 1),
        _ => {
            return error(
                &s,
                StatusCode::NOT_FOUND,
                format!("{action:?} isn't an action; use {ACTIONS}"),
            )
        }
    };
    let changed = match r {
        Ok(c) => c,
        Err(err) => {
            return error(
                &s,
                StatusCode::BAD_REQUEST,
                format!("couldn't {action}: {err}"),
            )
        }
    };
    if changed == 0 {
        let msg = format!(
            "#{n} is {}, so there was nothing to {action}",
            before.status().label().to_lowercase()
        );
        return error(&s, StatusCode::CONFLICT, msg);
    }
    match incident_json(&s, n, false).await {
        Ok(Some(mut v)) => {
            if let Value::Object(m) = &mut v {
                m.insert("ok".into(), json!(true));
            }
            Json(v).into_response()
        }
        Ok(None) => error(
            &s,
            StatusCode::NOT_FOUND,
            format!("there's no incident #{n}"),
        ),
        Err(e) => internal(&s, e),
    }
}
