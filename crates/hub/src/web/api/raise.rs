//! `POST /api/v1/alarms`: raise a real alarm from a script (D61), and
//! `POST /api/v1/alarms/{id}/resolve`: say it's over.

use super::alarms::view;
use super::{ApiError, ApiResult, ApiUser, St};
use crate::db;
use crate::engine::{RaiseError, RaiseRequest, Source};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use serde_json::Value;

fn bad(msg: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, msg)
}

pub async fn raise(
    State(s): St,
    u: ApiUser,
    body: axum::body::Bytes,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let b: RaiseRequest = serde_json::from_slice(&body).map_err(|e| {
        bad(format!(
            "expected {{\"title\": \"Freezer is warm\", \"level\": \"p-high\"}}: {e}"
        ))
    })?;
    let r = match s.engine.raise_request(b, Source::Api, &u.actor()).await {
        Ok(r) => r,
        Err(RaiseError::Bad(m)) => return Err(bad(m)),
        Err(RaiseError::NotFound(m)) => return Err(ApiError::new(StatusCode::NOT_FOUND, m)),
        Err(RaiseError::Other(e)) => return Err(e.into()),
    };
    let a = db::alarm(&s.engine.db, r.id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "the alarm vanished"))?;
    let code = if r.created {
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
