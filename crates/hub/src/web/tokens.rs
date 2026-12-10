//! People › (person) › API tokens: personal tokens for the scripts API
//! (api.md § Scripts API). People make their own, since a token acts as
//! them; admins can see and revoke anyone's. A token is shown once.

use super::auth::Layout;
use super::people::load;
use super::{bad_request, render, St, User, WebError, WebResult};
use crate::db::{self, ApiToken, Person};
use crate::time::date_time;
use askama::Template;
use axum::extract::{Form, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

pub fn router() -> Router<Arc<super::AppState>> {
    Router::new()
        .route("/people/{id}/tokens", get(page).post(create))
        .route("/people/{id}/tokens/{tid}/delete", post(delete))
}

pub struct TokenRow {
    pub t: ApiToken,
    pub created: String,
    pub last_used: String,
}

#[derive(Template)]
#[template(path = "tokens.html")]
struct Page {
    l: Layout,
    p: Person,
    rows: Vec<TokenRow>,
    is_me: bool,
    base: String,
    /// Right after one is made: its name and the whole token.
    made: Option<(String, String)>,
    /// The token in the examples: the new one, or a placeholder.
    shown: String,
}

async fn show(
    s: &super::AppState,
    u: User,
    p: Person,
    made: Option<(String, String)>,
) -> WebResult<Response> {
    let rows = db::api_tokens(&s.engine.db, p.id)
        .await?
        .into_iter()
        .map(|t| TokenRow {
            created: date_time(t.created_at),
            last_used: t
                .last_used_at
                .map(date_time)
                .unwrap_or_else(|| "Never".into()),
            t,
        })
        .collect();
    Ok(render(&Page {
        l: u.layout("people", format!("{}'s API tokens", p.name)),
        is_me: p.id == u.person.id,
        base: s.engine.public_url.clone(),
        rows,
        shown: made
            .as_ref()
            .map(|m| m.1.clone())
            .unwrap_or_else(|| "<token>".into()),
        made,
        p,
    }))
}

async fn page(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    show(&s, u, p, None).await
}

#[derive(Deserialize)]
pub struct NewToken {
    #[serde(default)]
    name: String,
}

async fn create(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    Form(f): Form<NewToken>,
) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    if p.id != u.person.id {
        let msg = format!(
            "A token acts as the person who has it, so only {} can make one.",
            p.name
        );
        return Err(WebError::Status(StatusCode::FORBIDDEN, msg));
    }
    let name: String = f.name.trim().chars().take(60).collect();
    if name.is_empty() {
        return Err(bad_request(
            "Give the token a name, like the script or computer that uses it.",
        ));
    }
    let db = &s.engine.db;
    let (tid, token) = db::create_api_token(db, p.id, &name, s.engine.now()).await?;
    let change = json!({"api_token": name, "made": true});
    db::audit(
        db,
        s.engine.now(),
        Some(u.person.id),
        "api_token",
        &tid.to_string(),
        &change,
    )
    .await?;
    show(&s, u, p, Some((name, token))).await
}

async fn delete(State(s): St, u: User, Path((id, tid)): Path<(i64, i64)>) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    let db = &s.engine.db;
    if let Some(name) = db::delete_api_token(db, p.id, tid).await? {
        let change = json!({"api_token": name, "revoked": true});
        db::audit(
            db,
            s.engine.now(),
            Some(u.person.id),
            "api_token",
            &tid.to_string(),
            &change,
        )
        .await?;
    }
    Ok(Redirect::to(&format!("/people/{id}/tokens")).into_response())
}
