//! The trigger API (api.md): Lockdown's own `POST /api/v2/alerts`, and the
//! Events v2-compatible `POST /v2/enqueue` (V4). Both find the integration
//! by its key and hand a parsed `Event` to the engine. The scripts API
//! (`scripts`) reads and acts on incidents with personal tokens.

mod events_v2;
mod native;
mod scripts;

pub use native::{answer, parse};

use crate::db::{self, Integration, Service};
use crate::engine::{IngestError, IngestResult, Outcome};
use crate::web::AppState;
use axum::extract::DefaultBodyLimit;
use axum::routing::post;
use axum::Router;
use std::sync::Arc;

/// Bodies over this are refused with 413.
pub const MAX_BODY: usize = 64 * 1024;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/v2/alerts", post(native::with_header))
        .route("/api/v2/alerts/{key}", post(native::with_path))
        .route("/v2/enqueue", post(events_v2::enqueue))
        .merge(scripts::router())
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

/// Why a key didn't lead to a service.
pub enum KeyError {
    Missing,
    Unknown,
    Internal(anyhow::Error),
}

pub async fn lookup(s: &AppState, key: Option<&str>) -> Result<(Service, Integration), KeyError> {
    let key = key
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .ok_or(KeyError::Missing)?;
    let db = &s.engine.db;
    let integration = db::integration_by_key(db, key)
        .await
        .map_err(KeyError::Internal)?
        .ok_or(KeyError::Unknown)?;
    let service = db::service(db, integration.service_id)
        .await
        .map_err(KeyError::Internal)?
        .ok_or(KeyError::Unknown)?;
    Ok((service, integration))
}

pub async fn ingest(
    s: &AppState,
    service: &Service,
    integration: &Integration,
    ev: crate::engine::Event,
) -> Result<IngestResult, IngestError> {
    let r = s.engine.ingest(service, Some(integration), ev).await;
    if let Err(IngestError::Internal(e)) = &r {
        tracing::error!("ingest into {} failed: {e:#}", service.name);
    }
    r
}

/// A new alert was made (201), rather than an existing one changed (200).
pub fn is_new(r: &IngestResult) -> bool {
    matches!(r.result, Outcome::Created | Outcome::Grouped)
}

#[cfg(test)]
mod tests;
