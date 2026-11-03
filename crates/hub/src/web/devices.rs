//! Linking a desktop computer (D47) and revoking it.
//!
//! The agent opens `/devices/link` in the system browser. The person is
//! signed in to the page through OIDC as usual, confirms, and the browser
//! is sent back to the agent's loopback port with a one-time code. The
//! agent swaps the code (and its PKCE verifier) for its own long-lived
//! token at `/devices/token`. See `lockdown_protocol` for the steps.

use super::{forbidden, not_found, render, AppState, Layout, St, User, WebError, WebResult};
use crate::db;
use crate::time::{date_time, Millis, MINUTE};
use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Json;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use lockdown_protocol::{TokenRequest, TokenResponse, CALLBACK_PATH};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;

/// A code is good for this long, once.
const CODE_TTL: Millis = 5 * MINUTE;

struct PendingDevice {
    person: String,
    name: String,
    os: Option<String>,
    challenge: String,
    at: Millis,
}

/// Codes handed to agents and not yet swapped for a token. In memory: a
/// restart only means pressing "Sign in" again.
#[derive(Default)]
pub struct PendingDevices(Mutex<HashMap<String, PendingDevice>>);

#[derive(Deserialize)]
pub struct LinkQuery {
    #[serde(default)]
    name: String,
    #[serde(default)]
    os: String,
    port: u16,
    state: String,
    challenge: String,
}

#[derive(Template)]
#[template(path = "device_link.html")]
struct LinkPage {
    l: Layout,
    q: LinkQuery,
    os_name: &'static str,
}

fn os_name(os: &str) -> &'static str {
    match os {
        "macos" => "Mac",
        "windows" => "Windows PC",
        _ => "computer",
    }
}

pub async fn link_form(u: User, Query(mut q): Query<LinkQuery>) -> WebResult<Html<String>> {
    if q.port == 0 || q.challenge.len() < 43 || q.state.is_empty() {
        return Err(WebError::Status(
            StatusCode::BAD_REQUEST,
            "This link didn't come from a Lockdown agent. Press Sign in in the agent's settings again."
                .into(),
        ));
    }
    if q.name.trim().is_empty() {
        q.name = format!("{}'s {}", u.person.name, os_name(&q.os));
    }
    let os_name = os_name(&q.os);
    Ok(render(&LinkPage {
        l: u.page("settings", "Link this computer"),
        q,
        os_name,
    }))
}

/// Where the browser goes back to: always the agent's loopback port, so a
/// code can't be sent anywhere else.
fn callback_url(port: u16, code: &str, state: &str) -> String {
    let mut u = url::Url::parse(&format!("http://127.0.0.1:{port}{CALLBACK_PATH}")).unwrap();
    u.query_pairs_mut()
        .append_pair("code", code)
        .append_pair("state", state);
    u.to_string()
}

pub async fn link(State(s): St, u: User, Form(q): Form<LinkQuery>) -> WebResult<Response> {
    let name: String = q.name.trim().chars().take(60).collect();
    if name.is_empty() || q.port == 0 {
        return Err(WebError::Status(
            StatusCode::BAD_REQUEST,
            "Give the computer a name.".into(),
        ));
    }
    let code = db::random_token();
    let now = s.engine.clock.now();
    let mut pending = s.devices.0.lock().unwrap();
    pending.retain(|_, p| now - p.at < CODE_TTL);
    pending.insert(
        code.clone(),
        PendingDevice {
            person: u.person.id.clone(),
            name,
            os: Some(q.os.clone()).filter(|o| !o.is_empty()),
            challenge: q.challenge.clone(),
            at: now,
        },
    );
    Ok(Redirect::to(&callback_url(q.port, &code, &q.state)).into_response())
}

fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// The agent swaps its one-time code for its own long-lived token.
pub async fn token(State(s): St, Json(r): Json<TokenRequest>) -> Response {
    let now = s.engine.clock.now();
    let found = s.devices.0.lock().unwrap().remove(&r.code);
    let Some(p) = found.filter(|p| now - p.at < CODE_TTL) else {
        return (StatusCode::BAD_REQUEST, "unknown or expired code").into_response();
    };
    if challenge_of(&r.verifier) != p.challenge {
        return (StatusCode::BAD_REQUEST, "verifier doesn't match").into_response();
    }
    let created = db::create_device(&s.engine.db, &p.person, &p.name, p.os.as_deref(), now).await;
    let (device_id, token) = match created {
        Ok(t) => t,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")).into_response(),
    };
    let _ = db::audit(
        &s.engine.db,
        now,
        Some(&p.person),
        "device",
        &device_id,
        &json!({ "linked": p.name, "os": p.os }),
    )
    .await;
    s.engine.agents.changed.send_modify(|v| *v += 1);
    Json(TokenResponse { device_id, token }).into_response()
}

/// Admins revoke any computer; people revoke their own.
pub async fn revoke(State(s): St, u: User, Path(id): Path<String>) -> WebResult<Response> {
    let d = db::device(&s.engine.db, &id)
        .await?
        .ok_or_else(|| not_found("That computer"))?;
    if d.person_id != u.person.id && !u.is_admin() {
        return Err(forbidden());
    }
    db::delete_device(&s.engine.db, &id).await?;
    s.engine.agents.kick(&id);
    db::audit(
        &s.engine.db,
        s.engine.clock.now(),
        Some(&u.person.id),
        "device",
        &id,
        &json!({ "revoked": d.name }),
    )
    .await?;
    Ok(Redirect::to("/settings#computers").into_response())
}

pub struct ComputerView {
    pub id: String,
    pub name: String,
    pub person: String,
    pub about: String,
    pub online: bool,
    pub status: String,
    pub can_revoke: bool,
}

/// The Settings page's "Desktop computers" list.
pub async fn computers(s: &AppState, u: &User) -> WebResult<Vec<ComputerView>> {
    let names = super::alarms::names(&s.engine).await?;
    let mut out = vec![];
    for d in db::devices(&s.engine.db).await? {
        let live = s.engine.agents.state(&d.id);
        let status = match &live {
            Some(st) => {
                let mut t = if st.presence.in_use {
                    "Online · in use".to_string()
                } else {
                    "Online · idle".to_string()
                };
                if !st.showing.is_empty() {
                    t.push_str(&format!(" · showing {} alarm(s)", st.showing.len()));
                }
                t
            }
            None => match d.last_seen_at {
                Some(at) => format!("Offline · last seen {}", date_time(at)),
                None => "Offline".into(),
            },
        };
        let mut about = vec![os_name(d.os.as_deref().unwrap_or_default()).to_string()];
        if let Some(v) = &d.version {
            about.push(format!("agent {v}"));
        }
        if d.has_stream_deck {
            about.push("Stream Deck".into());
        }
        if let Some(at) = d.paired_at {
            about.push(format!("linked {}", date_time(at)));
        }
        out.push(ComputerView {
            can_revoke: u.is_admin() || d.person_id == u.person.id,
            person: names
                .get(&d.person_id)
                .cloned()
                .unwrap_or(d.person_id.clone()),
            id: d.id,
            name: d.name,
            about: about.join(" · "),
            online: live.is_some(),
            status,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_only_goes_back_to_loopback() {
        assert_eq!(
            callback_url(53682, "abc", "x y"),
            "http://127.0.0.1:53682/lockdown-callback?code=abc&state=x+y"
        );
    }

    #[test]
    fn challenge_is_base64url_sha256() {
        // RFC 7636 appendix B.
        assert_eq!(
            challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
