//! `POST /api/v1/alarms`: raise a real alarm from a script (D61), and
//! `POST /api/v1/alarms/{id}/resolve`: say it's over.

use super::alarms::view;
use super::{ApiError, ApiResult, ApiUser, St};
use crate::db;
use crate::engine::ApiAlarm;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use lockdown_protocol::Level;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RaiseBody {
    title: String,
    /// Not needed when resolving by key.
    #[serde(default)]
    level: Option<String>,
    policy: Option<String>,
    person: Option<String>,
    backup: Option<String>,
    /// `condition` (default) or `event`.
    kind: Option<String>,
    depends: Option<String>,
    description: Option<String>,
    key: Option<String>,
    /// With `key`: the problem is over.
    #[serde(default)]
    resolved: bool,
}

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, msg)
}

pub async fn raise(
    State(s): St,
    u: ApiUser,
    body: axum::body::Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let b: RaiseBody = serde_json::from_slice(&body).map_err(|e| {
        bad(format!(
            "expected {{\"title\": \"Freezer is warm\", \"level\": \"p1\"}}: {e}"
        ))
    })?;
    let title = b.title.trim().to_string();
    if title.is_empty() || title.chars().count() > 200 {
        return Err(bad("title must be 1 to 200 characters"));
    }
    let key = b
        .key
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty());
    if key.as_ref().is_some_and(|k| k.chars().count() > 100) {
        return Err(bad("key must be at most 100 characters"));
    }

    if b.resolved {
        let key = key.ok_or_else(|| bad("resolving by title needs the key it was raised with"))?;
        let a = s
            .engine
            .api_alarm_by_key(&title, &key)
            .await?
            .ok_or_else(|| {
                ApiError::new(
                    StatusCode::NOT_FOUND,
                    "no alarm going with that title and key",
                )
            })?;
        s.engine.source_ended(a.id, &u.actor()).await?;
        let a = db::alarm(&s.engine.db, a.id).await?.unwrap_or(a);
        return Ok((StatusCode::OK, Json(view(&s, &a, &u, false).await?)));
    }

    let level: Level = b
        .level
        .as_deref()
        .ok_or_else(|| bad("level is needed: e, p1, p2 or p3"))?
        .parse()
        .map_err(|e: lockdown_protocol::UnknownLevel| bad(e.to_string()))?;
    if let Some(p) = &b.policy {
        if db::policy(&s.engine.db, p).await?.is_none() {
            return Err(bad(format!("no escalation policy {p:?}")));
        }
    }
    for p in [&b.person, &b.backup].into_iter().flatten() {
        if db::person(&s.engine.db, p).await?.is_none() {
            return Err(bad(format!("no person {p:?}")));
        }
    }
    let event = match b.kind.as_deref() {
        None | Some("condition") => false,
        Some("event") => true,
        Some(k) => return Err(bad(format!("no kind {k:?}: use condition or event"))),
    };
    let (id, created) = s
        .engine
        .raise(
            ApiAlarm {
                title,
                level,
                policy: b.policy,
                person: b.person,
                backup: b.backup,
                event,
                depends: b.depends,
                description: b.description,
                key,
            },
            &u.actor(),
        )
        .await?;
    let a = db::alarm(&s.engine.db, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "the alarm vanished"))?;
    let code = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((code, Json(view(&s, &a, &u, false).await?)))
}

pub async fn resolve(State(s): St, u: ApiUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let a = db::alarm(&s.engine.db, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("no alarm {id}")))?;
    s.engine
        .source_ended(a.id, &u.actor())
        .await
        .map_err(|e| ApiError::new(StatusCode::CONFLICT, format!("{e:#}")))?;
    let a = db::alarm(&s.engine.db, id).await?.unwrap_or(a);
    Ok(Json(view(&s, &a, &u, false).await?))
}
