//! The JSON API at `/api/v1` (D60), for people's own scripts, shortcuts
//! and dashboards. Nothing needs it (D44): it does what the hub page's
//! alarm buttons do, as the person whose token it is.
//!
//! It can read alarms, act on them, raise real alarms (D61) and start
//! drills. It can't change people, policies or rules (those stay on the
//! page) (P54). The guide is the Guide's API tab.

mod alarms;
mod raise;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_raise;

use super::AppState;
use crate::db::{self, PersonRow};
use crate::engine::Actor;
use crate::time::Millis;
use axum::extract::{FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::SecondsFormat;
use lockdown_protocol::Level;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

type St = State<Arc<AppState>>;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/me", get(me))
        .route("/status", get(status))
        .route("/alarms", get(alarms::list).post(raise::raise))
        .route("/alarms/{id}", get(alarms::one))
        .route("/alarms/{id}/note", put(alarms::note))
        .route("/alarms/{id}/resolve", post(raise::resolve))
        .route("/alarms/{id}/{action}", post(alarms::act))
        .route("/drills", post(drill))
        .route("/policies", get(policies))
        .route("/people", get(people))
        .fallback(|| async { ApiError::new(StatusCode::NOT_FOUND, "no such API endpoint") })
}

// ---------------------------------------------------------------- errors

/// Every error is `{"error": "..."}` with a fitting status.
pub struct ApiError(StatusCode, String);

impl ApiError {
    pub fn new(code: StatusCode, msg: impl Into<String>) -> ApiError {
        ApiError(code, msg.into())
    }
    fn bad(msg: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::BAD_REQUEST, msg)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut r = (self.0, Json(json!({ "error": self.1 }))).into_response();
        if self.0 == StatusCode::UNAUTHORIZED {
            r.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
        }
        r
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

type ApiResult<T> = Result<T, ApiError>;

// ---------------------------------------------------------------- who's calling

/// The person a token acts as. Every endpoint needs one.
pub struct ApiUser {
    pub person: PersonRow,
    /// The token's name, shown on the timeline: "from API (Shortcuts)".
    pub token_name: String,
}

impl ApiUser {
    fn actor(&self) -> Actor {
        Actor::person(&self.person.id, &format!("API ({})", self.token_name))
    }
}

impl FromRequestParts<Arc<AppState>> for ApiUser {
    type Rejection = ApiError;

    async fn from_request_parts(p: &mut Parts, s: &Arc<AppState>) -> Result<Self, ApiError> {
        let unauthorized = |m: &str| ApiError::new(StatusCode::UNAUTHORIZED, m);
        let token = p
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .ok_or_else(|| {
                unauthorized("send your token as Authorization: Bearer ldk_… (Guide › API)")
            })?;
        let now = s.engine.clock.now();
        let (id, token_name) = db::api_token_person(&s.engine.db, token, now)
            .await?
            .ok_or_else(|| unauthorized("unknown or revoked token"))?;
        let person = db::person(&s.engine.db, &id)
            .await?
            .ok_or_else(|| unauthorized("this token's person no longer exists"))?;
        Ok(ApiUser { person, token_name })
    }
}

/// A time for scripts: RFC 3339 in the hub's time zone.
pub fn iso(ms: Millis) -> String {
    crate::time::local(ms).to_rfc3339_opts(SecondsFormat::Secs, false)
}

pub fn level_json(n: i64) -> Value {
    let l = Level::from_number(n).unwrap_or(Level::Medium);
    json!({ "code": l.code(), "name": l.display_name(), "label": l.label(), "number": n })
}

// ---------------------------------------------------------------- endpoints

async fn me(u: ApiUser) -> Json<Value> {
    Json(json!({
        "id": u.person.id,
        "name": u.person.name,
        "admin": u.person.is_admin(),
        "token": u.token_name,
    }))
}

async fn status(State(s): St, _u: ApiUser) -> ApiResult<Json<Value>> {
    let sum = s.engine.summary().await?;
    let code = |n: i64| Level::from_number(n).map(|l| l.code());
    Ok(Json(json!({
        "level": code(sum.level),
        "unacked_level": code(sum.unacked_level),
        "active": sum.active_count,
        "drill": sum.drill,
        "alarms": sum.alarms.iter().map(|a| json!({
            "id": a.id,
            "title": a.title,
            "level": a.code,
            "state": a.state,
            "drill": a.drill,
        })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct DrillBody {
    level: String,
    #[serde(default)]
    policy: Option<String>,
}

/// Always a drill (Grafana-first): labelled DRILL everywhere.
async fn drill(
    State(s): St,
    u: ApiUser,
    body: axum::body::Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let b: DrillBody = serde_json::from_slice(&body)
        .map_err(|e| ApiError::bad(format!("expected {{\"level\": \"p-medium\"}}: {e}")))?;
    let level: Level = b
        .level
        .parse()
        .map_err(|e: lockdown_protocol::UnknownLevel| ApiError::bad(e.to_string()))?;
    if let Some(p) = &b.policy {
        if db::policy(&s.engine.db, p).await?.is_none() {
            return Err(ApiError::bad(format!("no escalation policy {p:?}")));
        }
    }
    let id = s
        .engine
        .drill(level, b.policy.as_deref(), &u.actor())
        .await?;
    let a = db::alarm(&s.engine.db, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "the drill vanished"))?;
    let view = alarms::view(&s, &a, &u, false).await?;
    Ok((StatusCode::CREATED, Json(view)))
}

async fn policies(State(s): St, _u: ApiUser) -> ApiResult<Json<Value>> {
    let people = db::people(&s.engine.db).await?;
    let list: Vec<Value> = db::policies(&s.engine.db)
        .await?
        .into_iter()
        .map(|p| {
            json!({
                "slug": p.slug,
                "name": p.name,
                "summary": super::policies::summary(&p, &people),
                "layers": p.layers.len(),
            })
        })
        .collect();
    Ok(Json(json!({ "policies": list })))
}

async fn people(State(s): St, _u: ApiUser) -> ApiResult<Json<Value>> {
    let list: Vec<Value> = db::people(&s.engine.db)
        .await?
        .into_iter()
        .map(|p| json!({ "id": p.id, "name": p.name, "admin": p.is_admin() }))
        .collect();
    Ok(Json(json!({ "people": list })))
}
