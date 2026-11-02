//! The machine endpoints: Grafana's webhook, `/metrics`, live updates and
//! the page's static files.

use super::{St, User};
use crate::engine::{IncomingAlert, Source};
use crate::grafana::WebhookPayload;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::stream::Stream;
use serde_json::json;
use std::convert::Infallible;
use tokio_stream::wrappers::WatchStream;
use tokio_stream::StreamExt as _;

fn bearer_ok(headers: &HeaderMap, expected: &str) -> bool {
    let Some(v) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some(token) = v.strip_prefix("Bearer ") else {
        return false;
    };
    // Constant-time compare.
    token.len() == expected.len()
        && token
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

pub async fn grafana_hook(
    State(s): St,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(body): Json<WebhookPayload>,
) -> Response {
    if !bearer_ok(&headers, &s.webhook_secret) {
        return (StatusCode::UNAUTHORIZED, "wrong webhook credentials").into_response();
    }
    let mut ids = vec![];
    for a in body.alerts {
        let firing = a.status == "firing";
        match s
            .engine
            .alert(IncomingAlert {
                labels: a.labels,
                annotations: a.annotations,
                fingerprint: a.fingerprint,
                firing,
                source: Source::Webhook {
                    chain: slug.clone(),
                },
            })
            .await
        {
            Ok(id) => ids.extend(id),
            Err(e) => {
                tracing::error!("webhook: {e:#}");
                return (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response();
            }
        }
    }
    Json(json!({ "alarms": ids })).into_response()
}

pub async fn metrics(State(s): St) -> Response {
    match crate::metrics::render(&s.engine).await {
        Ok(body) => ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    }
}

/// Server-sent events: one `change` event whenever alarm state changes.
pub async fn live(State(s): St, _u: User) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let stream = WatchStream::from_changes(s.engine.changed.subscribe())
        .map(|_| Ok(Event::default().event("change").data("1")));
    Sse::new(stream).keep_alive(KeepAlive::default())
}

pub async fn css() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/css"),
            (header::CACHE_CONTROL, "max-age=300"),
        ],
        include_str!("../../static/app.css"),
    )
        .into_response()
}

/// Barlow Condensed Bold, the display font (SIL OFL, `static/fonts/OFL.txt`).
pub async fn font() -> Response {
    (
        [
            (header::CONTENT_TYPE, "font/woff2"),
            (header::CACHE_CONTROL, "max-age=31536000, immutable"),
        ],
        &include_bytes!("../../static/fonts/barlow-condensed-700.woff2")[..],
    )
        .into_response()
}

pub async fn js() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/javascript"),
            (header::CACHE_CONTROL, "max-age=300"),
        ],
        include_str!("../../static/app.js"),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cookies() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            "a=1; lockdown_session=xyz; b=2".parse().unwrap(),
        );
        assert_eq!(
            super::super::cookie(&h, "lockdown_session").as_deref(),
            Some("xyz")
        );
        assert_eq!(super::super::cookie(&h, "missing"), None);
    }

    #[test]
    fn bearer_check() {
        let mut h = HeaderMap::new();
        assert!(!bearer_ok(&h, "abc"));
        h.insert(header::AUTHORIZATION, "Bearer abc".parse().unwrap());
        assert!(bearer_ok(&h, "abc"));
        assert!(!bearer_ok(&h, "abd"));
        assert!(!bearer_ok(&h, "abcd"));
    }
}
