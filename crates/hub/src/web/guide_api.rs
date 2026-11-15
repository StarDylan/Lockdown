//! Guide › API (D60): make a personal token, then a step-by-step guide to
//! the JSON API with this hub's address and escalation policies filled in.

use super::{forbidden, not_found, render, Layout, St, User, WebResult};
use crate::db;
use crate::time::date_time;
use askama::Template;
use axum::extract::{Form, Path, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde_json::json;

pub struct TokenView {
    pub id: i64,
    pub name: String,
    /// Shown only on an admin's list of everyone's tokens.
    pub person: String,
    pub created: String,
    pub used: String,
}

#[derive(Template)]
#[template(path = "guide_api.html")]
struct ApiGuidePage {
    l: Layout,
    /// Where scripts reach the hub, e.g. `https://lockdown.home.example`.
    base: String,
    tokens: Vec<TokenView>,
    /// Admins see everyone's tokens, with whose they are.
    all: bool,
    /// Just made: the token itself, shown this once.
    new_token: Option<String>,
    /// (slug, name) of every escalation policy.
    policies: Vec<(String, String)>,
}

async fn render_page(
    s: &super::AppState,
    u: &User,
    new_token: Option<String>,
) -> WebResult<Html<String>> {
    let names = super::alarms::names(&s.engine).await?;
    let all = u.is_admin();
    let mine = (!all).then_some(u.person.id.as_str());
    let tokens = db::api_tokens(&s.engine.db, mine)
        .await?
        .into_iter()
        .map(|t| TokenView {
            id: t.id,
            name: t.name,
            person: names.get(&t.person_id).cloned().unwrap_or(t.person_id),
            created: date_time(t.created_at),
            used: t
                .last_used_at
                .map(date_time)
                .unwrap_or_else(|| "Never".into()),
        })
        .collect();
    let policies = db::policies(&s.engine.db)
        .await?
        .into_iter()
        .map(|p| (p.slug, p.name))
        .collect();
    Ok(render(&ApiGuidePage {
        l: u.page("guide", "Guide: the API"),
        base: s.public_url.trim_end_matches('/').to_string(),
        tokens,
        all,
        new_token,
        policies,
    }))
}

pub async fn page(State(s): St, u: User) -> WebResult<Html<String>> {
    render_page(&s, &u, None).await
}

#[derive(serde::Deserialize)]
pub struct NewToken {
    #[serde(default)]
    name: String,
}

/// Makes a token for the signed-in person and shows it once.
pub async fn create(State(s): St, u: User, Form(f): Form<NewToken>) -> WebResult<Html<String>> {
    let name: String = f.name.trim().chars().take(60).collect();
    let name = if name.is_empty() {
        "My script".to_string()
    } else {
        name
    };
    let now = s.engine.clock.now();
    let (id, token) = db::create_api_token(&s.engine.db, &u.person.id, &name, now).await?;
    db::audit(
        &s.engine.db,
        now,
        Some(&u.person.id),
        "api_token",
        &id.to_string(),
        &json!({ "created": name }),
    )
    .await?;
    render_page(&s, &u, Some(token)).await
}

/// Your own tokens, or anyone's for admins.
pub async fn revoke(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    let t = db::api_token(&s.engine.db, id)
        .await?
        .ok_or_else(|| not_found("That token"))?;
    if t.person_id != u.person.id && !u.is_admin() {
        return Err(forbidden());
    }
    db::delete_api_token(&s.engine.db, id).await?;
    db::audit(
        &s.engine.db,
        s.engine.clock.now(),
        Some(&u.person.id),
        "api_token",
        &id.to_string(),
        &json!({ "revoked": t.name, "person": t.person_id }),
    )
    .await?;
    Ok(Redirect::to("/guide/api#tokens").into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_the_new_token_once_with_this_hubs_address() {
        let page = ApiGuidePage {
            l: Layout {
                title: "Guide".into(),
                nav: "guide",
                user_name: "Dylan".into(),
                user_id: "dylan".into(),
                is_admin: true,
                live: false,
                code_red: vec![],
                trouble: None,
            },
            base: "https://lockdown.home.example".into(),
            tokens: vec![TokenView {
                id: 3,
                name: "Shortcuts".into(),
                person: "Sam".into(),
                created: "Tue Nov 10, 2:14 PM".into(),
                used: "Never".into(),
            }],
            all: true,
            new_token: Some("ldk_abc123".into()),
            policies: vec![("household".into(), "Household".into())],
        };
        let html = page.render().unwrap();
        assert!(html.contains("ldk_abc123"));
        assert!(html.contains("https://lockdown.home.example/api/v1/status"));
        assert!(html.contains("/guide/api/tokens/3/revoke"));
        assert!(html.contains("<code>household</code>"));
        assert!(html.contains("https://lockdown.home.example/api/v1/alarms</pre>"));
        assert!(html.contains(r#"href="/guide/api" aria-current="page""#));
    }
}
