//! Sign-in pages (D46): anyone Dylan's OIDC provider signs in may use the
//! hub; members of the admin group (D49) may change settings. The first
//! sign-in links the provider's account to a hub person.

use super::oidc::Claims;
use super::{cookie, render, AppState, St, User, WebError, WebResult};
use crate::db::{self, PersonRow};
use anyhow::anyhow;
use askama::Template;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::json;

pub const SESSION_COOKIE: &str = "lockdown_session";
pub(super) const LINK_COOKIE: &str = "lockdown_link";
/// Sessions last a year; the provider is asked again after that.
const SESSION_DAYS: i64 = 365;

fn session_cookie(s: &AppState, token: &str) -> HeaderValue {
    let secure = if s.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        SESSION_DAYS * 86_400
    ))
    .expect("cookie is ASCII")
}

pub(super) fn clear_cookie(name: &str) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{name}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0"
    ))
    .unwrap()
}

/// Only local paths, so sign-in can't bounce someone to another site.
fn safe_next(next: Option<&str>) -> String {
    match next {
        Some(n) if n.starts_with('/') && !n.starts_with("//") && !n.starts_with("/\\") => {
            n.to_string()
        }
        _ => "/".to_string(),
    }
}

pub(super) async fn start_session(
    s: &AppState,
    person: &PersonRow,
    claims: &Claims,
    next: &str,
) -> WebResult<Response> {
    let now = s.engine.clock.now();
    let oidc = s
        .oidc
        .as_ref()
        .ok_or_else(|| anyhow!("sign-in isn't set up"))?;
    // Roles follow the provider's groups at every sign-in (D49).
    let mut p = person.clone();
    p.roles = if oidc.is_admin(claims) {
        "admin,member"
    } else {
        "member"
    }
    .into();
    if p.roles != person.roles {
        db::upsert_person(&s.engine.db, &p, now).await?;
        db::audit(
            &s.engine.db,
            now,
            Some(&p.id),
            "person",
            &p.id,
            &json!({ "roles": p.roles, "from": "sign-in" }),
        )
        .await?;
    }
    let token =
        db::create_session(&s.engine.db, &p.id, now, now + SESSION_DAYS * 86_400_000).await?;
    let mut r = Redirect::to(next).into_response();
    r.headers_mut()
        .append(header::SET_COOKIE, session_cookie(s, &token));
    r.headers_mut()
        .append(header::SET_COOKIE, clear_cookie(LINK_COOKIE));
    Ok(r)
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// An unlinked person whose id or name matches the claims, if exactly one does.
fn auto_match<'a>(people: &'a [PersonRow], c: &Claims) -> Option<&'a PersonRow> {
    let keys: Vec<String> = [
        c.username.clone(),
        c.name.clone(),
        c.email
            .as_deref()
            .and_then(|e| e.split('@').next())
            .map(str::to_string),
        c.name
            .as_deref()
            .and_then(|n| n.split_whitespace().next())
            .map(str::to_string),
    ]
    .into_iter()
    .flatten()
    .map(|k| norm(&k))
    .filter(|k| !k.is_empty())
    .collect();
    let hits: Vec<&PersonRow> = people
        .iter()
        .filter(|p| keys.contains(&norm(&p.id)) || keys.contains(&norm(&p.name)))
        .collect();
    (hits.len() == 1).then(|| hits[0])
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
    let Some(oidc) = &s.oidc else {
        return render(&SignInPage {
            configured: false,
            signed_out: false,
            next,
            error: None,
            redirect_uri: format!("{}/auth/callback", s.public_url),
        })
        .into_response();
    };
    // Straight to the provider, unless they just signed out.
    if q.signed_out.is_some() && q.go.is_none() {
        return render(&SignInPage {
            configured: true,
            signed_out: true,
            next,
            error: None,
            redirect_uri: oidc.redirect_uri().to_string(),
        })
        .into_response();
    }
    match oidc
        .authorize_url(&s.logins, &next, s.engine.clock.now())
        .await
    {
        Ok(url) => Redirect::to(&url).into_response(),
        Err(e) => render(&SignInPage {
            configured: true,
            signed_out: false,
            next,
            error: Some(format!("Couldn't reach the sign-in provider: {e:#}")),
            redirect_uri: oidc.redirect_uri().to_string(),
        })
        .into_response(),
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
        return Err(WebError::Status(
            StatusCode::FORBIDDEN,
            format!(
                "The sign-in provider said: {} {}",
                e,
                q.error_description.unwrap_or_default()
            ),
        ));
    }
    let (code, state) = q
        .code
        .zip(q.state)
        .ok_or_else(|| anyhow!("the provider sent no code"))?;
    let pending = s
        .logins
        .logins
        .lock()
        .unwrap()
        .remove(&state)
        .ok_or_else(|| anyhow!("this sign-in expired or was already used; try again"))?;
    let now = s.engine.clock.now();
    let claims = oidc
        .finish(&code, &pending.verifier, &pending.nonce, now)
        .await?;

    if let Some(p) = db::person_by_subject(&s.engine.db, &claims.sub).await? {
        return start_session(&s, &p, &claims, &pending.next).await;
    }
    let unlinked = db::unlinked_people(&s.engine.db).await?;
    if let Some(p) = auto_match(&unlinked, &claims) {
        db::link_subject(&s.engine.db, &p.id, Some(&claims.sub)).await?;
        db::audit(
            &s.engine.db,
            now,
            Some(&p.id),
            "person",
            &p.id,
            &json!({ "linked_sign_in": claims.display_name() }),
        )
        .await?;
        return start_session(&s, p, &claims, &pending.next).await;
    }
    // Ask who they are.
    let token = db::random_token();
    {
        let mut links = s.logins.links.lock().unwrap();
        links.retain(|_, (_, _, at)| now - *at < 15 * 60_000);
        links.insert(token.clone(), (claims, pending.next, now));
    }
    let mut r = Redirect::to("/welcome").into_response();
    r.headers_mut().append(
        header::SET_COOKIE,
        HeaderValue::from_str(&format!(
            "{LINK_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age=900"
        ))
        .unwrap(),
    );
    Ok(r)
}

pub async fn sign_out(State(s): St, _u: User, headers: HeaderMap) -> WebResult<Response> {
    if let Some(t) = cookie(&headers, SESSION_COOKIE) {
        db::delete_session(&s.engine.db, &t).await?;
    }
    let mut r = Redirect::to("/sign-in?signed_out=1").into_response();
    r.headers_mut()
        .append(header::SET_COOKIE, clear_cookie(SESSION_COOKIE));
    Ok(r)
}

#[cfg(test)]
mod tests;
