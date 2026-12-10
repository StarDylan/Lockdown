//! The hub's one port: the web UI (ui.md), the trigger API, SSE,
//! `/healthz` and `/metrics`.

mod auth;
mod computers;
mod examples;
mod ha;
mod incident;
mod incidents;
mod integrations;
mod maintenance;
mod methods;
mod oidc;
mod people;
mod people_edit;
mod policies;
mod presence;
mod service_settings;
mod services;
mod sheet;
mod tokens;
mod trigger;
mod view;

pub use auth::User;
pub use oidc::{Oidc, OidcConfig, Pending};

use crate::engine::Engine;
use askama::Template;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::Router;
use futures_util::{Stream, StreamExt};
use std::sync::Arc;

pub struct AppState {
    pub engine: Arc<Engine>,
    pub ha: Arc<crate::ha::HaHub>,
    pub agents: Arc<crate::agents::AgentHub>,
    pub oidc: Option<Oidc>,
    pub logins: Pending,
}

pub type St = State<Arc<AppState>>;

pub fn router(state: Arc<AppState>) -> Router {
    let pages = Router::new()
        .route("/", get(|| async { Redirect::to("/incidents") }))
        .route("/incidents", get(incidents::list))
        .route("/incidents/bulk", post(incidents::bulk))
        .route(
            "/incidents/act/{action}",
            get(sheet::show_many).post(sheet::act_many),
        )
        .route(
            "/incidents/new",
            get(incidents::new_form).post(incidents::create),
        )
        .route("/incidents/{n}", get(incident::page))
        .route("/incidents/{n}/note", post(incident::add_note))
        .route("/incidents/{n}/urgency", post(incident::urgency))
        .route("/incidents/{n}/priority", post(incident::priority))
        .route("/incidents/{n}/{action}", get(sheet::show).post(sheet::act))
        .route("/services", get(services::list))
        .route(
            "/services/new",
            get(service_settings::new_form).post(service_settings::create),
        )
        .route("/services/{id}", get(services::activity))
        .route(
            "/services/{id}/integrations",
            get(services::integrations).post(integrations::create),
        )
        .route(
            "/services/{id}/settings",
            get(services::settings).post(service_settings::save),
        )
        .route(
            "/services/{id}/integrations/new",
            get(integrations::new_form),
        )
        .route("/escalation-policies", get(policies::list))
        .route(
            "/escalation-policies/new",
            get(policies::new_form).post(policies::create),
        )
        .route("/escalation-policies/{id}", get(policies::view))
        .route(
            "/escalation-policies/{id}/edit",
            get(policies::edit_form).post(policies::update),
        )
        .route("/escalation-policies/{id}/delete", post(policies::delete))
        .route("/people", get(people::list))
        .route("/people/{id}", get(people::page))
        .route("/people/{id}/presence", post(presence::save))
        .route(
            "/people/{id}/methods/new",
            get(methods::method_form).post(methods::method_create),
        )
        .route(
            "/people/{id}/methods/{mid}/delete",
            post(methods::method_delete),
        )
        .route(
            "/people/{id}/rules/new",
            get(people_edit::rule_new).post(people_edit::rule_create),
        )
        .route(
            "/people/{id}/rules/{rid}",
            get(people_edit::rule_edit).post(people_edit::rule_save),
        )
        .route(
            "/people/{id}/rules/{rid}/delete",
            post(people_edit::rule_delete),
        )
        .route(
            "/services/{id}/trigger",
            get(trigger::form).post(trigger::send),
        )
        .route("/services/{id}/trigger/preview", post(trigger::preview))
        .route("/maintenance", get(maintenance::list))
        .route(
            "/maintenance/new",
            get(maintenance::new_form).post(maintenance::create),
        )
        .route("/maintenance/{id}/end", post(maintenance::end))
        .route("/services/{id}/maintenance", post(maintenance::start_now))
        .route("/integrations", get(integrations::list))
        .route("/integrations/home-assistant/connect", post(ha::connect))
        .route(
            "/integrations/home-assistant/disconnect",
            post(ha::disconnect),
        )
        .route("/integrations/{id}", get(integrations::guide))
        .route("/integrations/{id}/rotate", post(integrations::rotate))
        .route("/integrations/{id}/delete", post(integrations::delete))
        .route("/events", get(events))
        .route("/sign-in", get(auth::sign_in))
        .route("/auth/callback", get(auth::callback))
        .route("/sign-out", post(auth::sign_out));
    Router::new()
        .merge(pages)
        .merge(crate::api::router())
        .merge(crate::ha::router())
        .merge(crate::agents::router())
        .merge(computers::router())
        .merge(tokens::router())
        .route("/healthz", get(healthz))
        .route("/metrics", get(metrics))
        .route(
            "/static/app.css",
            get(|| asset("text/css", include_str!("../../static/app.css"))),
        )
        .route(
            "/static/app.js",
            get(|| asset("text/javascript", include_str!("../../static/app.js"))),
        )
        .route(
            "/static/htmx.min.js",
            get(|| asset("text/javascript", include_str!("../../static/htmx.min.js"))),
        )
        .with_state(state)
}

async fn asset(kind: &'static str, body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        body,
    )
        .into_response()
}

async fn healthz(State(s): St) -> Response {
    match sqlx::query("SELECT 1").execute(&s.engine.db).await {
        Ok(_) => "ok".into_response(),
        Err(e) => (StatusCode::SERVICE_UNAVAILABLE, format!("database: {e}")).into_response(),
    }
}

async fn metrics(State(s): St) -> Response {
    match crate::metrics::render(&s.engine.db, s.agents.connected().len()).await {
        Ok(body) => ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body).into_response(),
        Err(e) => WebError::from(e).into_response(),
    }
}

/// `changed` events, one per incident change, for the live pages (ui.md).
async fn events(
    State(s): St,
    _u: User,
) -> Sse<impl Stream<Item = Result<SseEvent, std::convert::Infallible>>> {
    let rx = tokio_stream::wrappers::BroadcastStream::new(s.engine.subscribe());
    let stream = rx.map(|c| {
        let data = c.map(|c| c.incident.to_string()).unwrap_or_default();
        Ok(SseEvent::default().event("changed").data(data))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// Errors a page can return. Each one renders as a short page.
#[derive(Debug)]
pub enum WebError {
    /// Not signed in: go to sign-in, then back here.
    SignIn(String),
    Status(StatusCode, String),
    Internal(anyhow::Error),
}

pub type WebResult<T> = Result<T, WebError>;

impl<E: Into<anyhow::Error>> From<E> for WebError {
    fn from(e: E) -> Self {
        WebError::Internal(e.into())
    }
}

pub fn not_found(what: &str) -> WebError {
    WebError::Status(StatusCode::NOT_FOUND, format!("There's no {what}."))
}

pub fn bad_request(msg: impl Into<String>) -> WebError {
    WebError::Status(StatusCode::BAD_REQUEST, msg.into())
}

#[derive(Template)]
#[template(path = "message.html")]
struct MessagePage {
    title: String,
    text: String,
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        let (status, text) = match self {
            WebError::SignIn(next) => {
                let to = format!(
                    "/sign-in?next={}",
                    url::form_urlencoded::byte_serialize(next.as_bytes()).collect::<String>()
                );
                return Redirect::to(&to).into_response();
            }
            WebError::Status(s, t) => (s, t),
            WebError::Internal(e) => {
                tracing::error!("page failed: {e:#}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Something went wrong in Lockdown. The hub's log has the details.".into(),
                )
            }
        };
        let title = status.canonical_reason().unwrap_or("Error").to_string();
        (status, render(&MessagePage { title, text })).into_response()
    }
}

pub fn render(t: &impl Template) -> Response {
    match t.render() {
        Ok(html) => Html(html).into_response(),
        Err(e) => {
            tracing::error!("template failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "template error").into_response()
        }
    }
}

/// Reads a cookie by name.
pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

/// Every value of a repeated form field (`n=1&n=2`), which `Form` can't read.
pub fn form_values(body: &[u8], name: &str) -> Vec<String> {
    url::form_urlencoded::parse(body)
        .filter(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
