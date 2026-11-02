//! The hub's one port (D33, D44): the web page everyone uses, plus
//! Grafana's webhook, `/metrics` and `/healthz`. Everything a person sets
//! up or does happens in these pages; there is no separate API.

mod admin;
mod alarm;
mod alarms;
mod auth;
mod chain_form;
mod chains;
mod code_red;
mod guide;
mod history;
mod hooks;
mod oidc;
mod people;
mod presence;
mod sheet;
mod welcome;

use crate::db::{self, PersonRow};
use crate::engine::Engine;
use crate::ha::HaCache;
use crate::sync::Sync;
use askama::Template;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::Router;
use std::sync::{atomic::AtomicBool, Arc};

pub use oidc::OidcConfig;

pub fn auth_client(cfg: OidcConfig, public_url: &str) -> anyhow::Result<oidc::Oidc> {
    oidc::Oidc::new(cfg, public_url)
}

pub struct AppState {
    pub engine: Arc<Engine>,
    pub sync: Arc<Sync>,
    pub ha: Arc<HaCache>,
    pub mqtt_connected: Arc<AtomicBool>,
    pub grafana_configured: bool,
    pub webhook_secret: String,
    pub public_url: String,
    pub oidc: Option<oidc::Oidc>,
    pub logins: oidc::Pending,
}

type St = State<Arc<AppState>>;

pub fn router(state: Arc<AppState>) -> Router {
    let pages = Router::new()
        .route("/", get(alarms::index))
        .route("/alarms/{id}", get(alarms::detail))
        .route(
            "/alarms/{id}/{action}",
            get(alarms::sheet).post(alarms::act),
        )
        .route("/history", get(alarms::history))
        .route("/people", get(people::list))
        .route("/people/new", get(people::new_form).post(people::create))
        .route("/people/{id}", get(people::edit).post(people::save))
        .route("/people/{id}/test-push", post(people::test_push))
        .route("/people/{id}/unlink", post(people::unlink))
        .route("/people/{id}/delete", post(people::delete))
        .route("/entity-state", get(presence::entity_state))
        .route("/chains", get(chains::list))
        .route(
            "/chains/new",
            get(chains::new_form).post(chains::submit_new),
        )
        .route("/chains/{slug}", get(chains::edit).post(chains::submit))
        .route("/chains/{slug}/test", post(chains::test))
        .route("/chains/{slug}/delete", post(chains::delete))
        .route("/routes", get(admin::routes).post(admin::save_routes))
        .route("/guide", get(guide::guide))
        .route("/settings", get(admin::settings))
        .route("/settings/drill", post(admin::drill))
        .route("/settings/sync", post(admin::sync_now))
        .route("/audit", get(admin::audit))
        .route("/live", get(hooks::live))
        .route("/sign-out", post(auth::sign_out))
        .layer(middleware::from_fn(same_origin));

    Router::new()
        .merge(pages)
        .route("/sign-in", get(auth::sign_in))
        .route("/auth/callback", get(auth::callback))
        .route(
            "/welcome",
            get(welcome::welcome).post(welcome::welcome_pick),
        )
        .route("/static/app.css", get(hooks::css))
        .route("/static/app.js", get(hooks::js))
        .route("/healthz", get(|| async { "ok" }))
        .route("/metrics", get(hooks::metrics))
        .route("/hooks/grafana/{slug}", post(hooks::grafana_hook))
        .with_state(state)
}

// ---------------------------------------------------------------- errors

/// An error page, or a redirect to sign in.
pub enum WebError {
    Status(StatusCode, String),
    SignIn(String),
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        match self {
            WebError::SignIn(next) => {
                Redirect::to(&format!("/sign-in?next={}", url_encode(&next))).into_response()
            }
            WebError::Status(code, msg) => {
                let t = MessagePage {
                    title: match code {
                        StatusCode::FORBIDDEN => "Admins only",
                        StatusCode::NOT_FOUND => "Not found",
                        _ => "Something went wrong",
                    }
                    .into(),
                    message: msg,
                };
                (code, render(&t)).into_response()
            }
        }
    }
}

impl From<anyhow::Error> for WebError {
    fn from(e: anyhow::Error) -> Self {
        WebError::Status(StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}

pub type WebResult<T> = Result<T, WebError>;

pub fn not_found(what: &str) -> WebError {
    WebError::Status(StatusCode::NOT_FOUND, format!("{what} doesn't exist."))
}

pub fn forbidden() -> WebError {
    WebError::Status(
        StatusCode::FORBIDDEN,
        "Only Lockdown admins can change this.".into(),
    )
}

#[derive(Template)]
#[template(path = "message.html")]
struct MessagePage {
    title: String,
    message: String,
}

pub fn render<T: Template>(t: &T) -> Html<String> {
    match t.render() {
        Ok(s) => Html(s),
        Err(e) => {
            tracing::error!("template: {e}");
            Html(format!("<p>Template error: {e}</p>"))
        }
    }
}

pub fn url_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

// ---------------------------------------------------------------- the signed-in person

/// The signed-in person. Pages that take this redirect to sign-in if
/// there's no valid session.
pub struct User {
    pub person: PersonRow,
    pub code_red: Vec<code_red::CodeRed>,
}

impl User {
    pub fn is_admin(&self) -> bool {
        self.person.is_admin()
    }
    pub fn require_admin(&self) -> WebResult<()> {
        if self.is_admin() {
            Ok(())
        } else {
            Err(forbidden())
        }
    }
    pub fn page(&self, nav: &'static str, title: impl Into<String>) -> Layout {
        Layout {
            title: title.into(),
            nav,
            user_name: self.person.name.clone(),
            user_id: self.person.id.clone(),
            is_admin: self.is_admin(),
            live: false,
            code_red: self.code_red.clone(),
        }
    }
}

impl FromRequestParts<Arc<AppState>> for User {
    type Rejection = WebError;

    async fn from_request_parts(
        parts: &mut Parts,
        s: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let next = parts
            .uri
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "/".into());
        let next = if parts.method == Method::GET {
            next
        } else {
            "/".into()
        };
        let Some(token) = cookie(&parts.headers, auth::SESSION_COOKIE) else {
            return Err(WebError::SignIn(next));
        };
        let now = s.engine.clock.now();
        let Some(id) = db::session_person(&s.engine.db, &token, now).await? else {
            return Err(WebError::SignIn(next));
        };
        let Some(person) = db::person(&s.engine.db, &id).await? else {
            return Err(WebError::SignIn(next));
        };
        let code_red = code_red::load(&s.engine, &person.id).await?;
        Ok(User { person, code_red })
    }
}

/// What every page's frame needs.
pub struct Layout {
    pub title: String,
    pub nav: &'static str,
    pub user_name: String,
    pub user_id: String,
    pub is_admin: bool,
    /// Reload when alarms change.
    pub live: bool,
    pub code_red: Vec<code_red::CodeRed>,
}

impl Layout {
    /// Someone signed in hasn't acknowledged a CODE RED yet: the full takeover.
    pub fn code_red_loud(&self) -> bool {
        self.code_red.iter().any(|r| !r.acked)
    }
    pub fn code_red_drill(&self) -> bool {
        self.code_red.iter().all(|r| r.drill)
    }
    pub fn live(mut self) -> Self {
        self.live = true;
        self
    }
}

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

/// Rejects form posts from other sites (the session cookie is also
/// SameSite=Lax).
async fn same_origin(req: Request, next: Next) -> Response {
    if req.method() == Method::POST {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or_default()
            .to_string();
        if let Some(origin) = req
            .headers()
            .get(header::ORIGIN)
            .and_then(|o| o.to_str().ok())
        {
            let origin_host = origin.split("://").nth(1).unwrap_or(origin);
            if origin != "null" && origin_host != host {
                return (StatusCode::FORBIDDEN, "cross-site form post refused").into_response();
            }
        }
    }
    next.run(req).await
}
