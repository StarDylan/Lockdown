//! Sign-in (D46): anyone the OIDC provider signs in may use the hub, and
//! the first sign-in creates their person (V23). Members of the admin
//! group (D49) can change setup.

use super::{cookie, render, AppState, St, WebError, WebResult};
use crate::db::{self, Person};
use crate::time::DAY;
use anyhow::anyhow;
use askama::Template;
use axum::extract::{FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use std::sync::Arc;

pub const SESSION_COOKIE: &str = "lockdown_session";
/// Sessions last a year; the provider is asked again after that.
const SESSION_DAYS: i64 = 365;

/// The signed-in person. Pages that take this send people without a
/// session to sign-in first.
pub struct User {
    pub person: Person,
    /// For the nav badge.
    pub triggered: i64,
}

impl User {
    pub fn require_admin(&self) -> WebResult<()> {
        if self.person.is_admin {
            Ok(())
        } else {
            Err(WebError::Status(
                StatusCode::FORBIDDEN,
                "Only admins (the lockdown-admin group) can change this.".into(),
            ))
        }
    }

    pub fn actor(&self) -> crate::engine::Actor {
        crate::engine::Actor::Person(self.person.clone())
    }

    pub fn layout(&self, nav: &'static str, title: impl Into<String>) -> Layout {
        Layout {
            title: title.into(),
            nav,
            person_id: self.person.id,
            name: self.person.name.clone(),
            initials: self.person.initials(),
            is_admin: self.person.is_admin,
            triggered: self.triggered,
        }
    }
}

/// What every page's frame needs.
pub struct Layout {
    pub title: String,
    pub nav: &'static str,
    pub person_id: i64,
    pub name: String,
    pub initials: String,
    pub is_admin: bool,
    pub triggered: i64,
}

impl FromRequestParts<Arc<AppState>> for User {
    type Rejection = WebError;

    async fn from_request_parts(parts: &mut Parts, s: &Arc<AppState>) -> Result<Self, WebError> {
        let next = match parts.method {
            Method::GET => parts
                .uri
                .path_and_query()
                .map(|p| p.as_str().to_string())
                .unwrap_or_else(|| "/".into()),
            _ => "/".into(),
        };
        let token =
            cookie(&parts.headers, SESSION_COOKIE).ok_or_else(|| WebError::SignIn(next.clone()))?;
        let person = db::session_person(&s.engine.db, &token, s.engine.now())
            .await?
            .ok_or(WebError::SignIn(next))?;
        // Changes must come from this site's own pages.
        if parts.method != Method::GET && !same_origin(&parts.headers) {
            return Err(WebError::Status(
                StatusCode::FORBIDDEN,
                "That request came from another site.".into(),
            ));
        }
        let triggered = db::counts(&s.engine.db, 0, person.id).await?.triggered;
        Ok(User { person, triggered })
    }
}

/// Browsers send `Origin` (or at least `Sec-Fetch-Site`) on form posts; a
/// different host means another site is posting. Missing headers are allowed
/// so plain clients and tests work, and `SameSite=Lax` covers old browsers.
fn same_origin(h: &HeaderMap) -> bool {
    if let Some(site) = h.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        return matches!(site, "same-origin" | "none");
    }
    match (
        h.get(header::ORIGIN).and_then(|v| v.to_str().ok()),
        h.get(header::HOST).and_then(|v| v.to_str().ok()),
    ) {
        (Some(origin), Some(host)) => origin.split("://").nth(1) == Some(host),
        _ => true,
    }
}

fn session_cookie(secure: bool, token: &str, max_age: i64) -> HeaderValue {
    let secure = if secure { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .expect("cookie is ASCII")
}

/// Only local paths, so sign-in can't bounce someone to another site.
fn safe_next(next: Option<&str>) -> String {
    match next {
        Some(n) if n.starts_with('/') && !n.starts_with("//") && !n.starts_with("/\\") => {
            n.to_string()
        }
        _ => "/incidents".to_string(),
    }
}

#[derive(Template)]
#[template(path = "sign_in.html")]
struct SignInPage {
    configured: bool,
    signed_out: bool,
    next: String,
    error: Option<String>,
    redirect_uri: String,
}

#[derive(Deserialize)]
pub struct SignInQuery {
    next: Option<String>,
    signed_out: Option<String>,
    go: Option<String>,
}

pub async fn sign_in(State(s): St, Query(q): Query<SignInQuery>) -> Response {
    let next = safe_next(q.next.as_deref());
    let redirect_uri = match &s.oidc {
        Some(o) => o.redirect_uri().to_string(),
        None => format!("{}/auth/callback", s.engine.public_url),
    };
    let page = |configured, signed_out, error| {
        render(&SignInPage {
            configured,
            signed_out,
            next: next.clone(),
            error,
            redirect_uri: redirect_uri.clone(),
        })
    };
    let Some(oidc) = &s.oidc else {
        return page(false, false, None);
    };
    if q.signed_out.is_some() && q.go.is_none() {
        return page(true, true, None);
    }
    match oidc.authorize_url(&s.logins, &next, s.engine.now()).await {
        Ok(url) => Redirect::to(&url).into_response(),
        Err(e) => page(
            true,
            false,
            Some(format!("Couldn't reach the sign-in provider: {e:#}")),
        ),
    }
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

pub async fn callback(State(s): St, Query(q): Query<CallbackQuery>) -> WebResult<Response> {
    let oidc = s
        .oidc
        .as_ref()
        .ok_or_else(|| anyhow!("sign-in isn't set up"))?;
    if let Some(e) = q.error {
        let why = format!(
            "The sign-in provider said: {e} {}",
            q.error_description.unwrap_or_default()
        );
        return Err(WebError::Status(StatusCode::FORBIDDEN, why));
    }
    let (code, state) = q
        .code
        .zip(q.state)
        .ok_or_else(|| anyhow!("the provider sent no code"))?;
    let pending = s.logins.logins.lock().unwrap().remove(&state);
    let pending = pending.ok_or_else(|| {
        WebError::Status(
            StatusCode::BAD_REQUEST,
            "This sign-in expired or was already used. Try again.".into(),
        )
    })?;
    let now = s.engine.now();
    let claims = oidc
        .finish(&code, &pending.verifier, &pending.nonce, now)
        .await?;
    let person = db::sign_in_person(
        &s.engine.db,
        &claims.sub,
        &claims.display_name(),
        claims.email.as_deref(),
        oidc.is_admin(&claims),
        now,
    )
    .await?;
    let token = db::create_session(&s.engine.db, person.id, now, now + SESSION_DAYS * DAY).await?;
    let secure = s.engine.public_url.starts_with("https://");
    let mut r = Redirect::to(&pending.next).into_response();
    r.headers_mut().append(
        header::SET_COOKIE,
        session_cookie(secure, &token, SESSION_DAYS * 86_400),
    );
    Ok(r)
}

pub async fn sign_out(State(s): St, _u: User, headers: HeaderMap) -> WebResult<Response> {
    if let Some(t) = cookie(&headers, SESSION_COOKIE) {
        db::delete_session(&s.engine.db, &t).await?;
    }
    let mut r = Redirect::to("/sign-in?signed_out=1").into_response();
    r.headers_mut()
        .append(header::SET_COOKIE, session_cookie(false, "", 0));
    Ok(r)
}
