//! First sign-in: "Which person are you?" when the provider's account
//! doesn't match exactly one hub person.

use super::auth::{start_session, LINK_COOKIE};
use super::oidc::Claims;
use super::{cookie, render, AppState, St, WebError, WebResult};
use crate::db::{self, PersonRow};
use askama::Template;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

#[derive(Template)]
#[template(path = "welcome.html")]
struct WelcomePage {
    who: String,
    people: Vec<PersonRow>,
}

fn link_claims(s: &AppState, headers: &HeaderMap) -> WebResult<(String, Claims, String)> {
    let token = cookie(headers, LINK_COOKIE).ok_or_else(|| WebError::SignIn("/".into()))?;
    let links = s.logins.links.lock().unwrap();
    let (c, next, _) = links
        .get(&token)
        .cloned()
        .ok_or_else(|| WebError::SignIn("/".into()))?;
    Ok((token, c, next))
}

pub async fn welcome(State(s): St, headers: HeaderMap) -> WebResult<Response> {
    let (_, claims, _) = link_claims(&s, &headers)?;
    Ok(render(&WelcomePage {
        who: claims.display_name(),
        people: db::unlinked_people(&s.engine.db).await?,
    })
    .into_response())
}

#[derive(Deserialize)]
pub struct WelcomeForm {
    person: String,
}

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

pub async fn welcome_pick(
    State(s): St,
    headers: HeaderMap,
    Form(f): Form<WelcomeForm>,
) -> WebResult<Response> {
    let (token, claims, next) = link_claims(&s, &headers)?;
    let now = s.engine.clock.now();
    let person = if f.person == "__new" {
        let name = claims.display_name();
        let mut id = slugify(claims.username.as_deref().unwrap_or(&name));
        if id.is_empty() {
            id = "person".into();
        }
        let base = id.clone();
        let mut n = 2;
        while db::person(&s.engine.db, &id).await?.is_some() {
            id = format!("{base}-{n}");
            n += 1;
        }
        let p = PersonRow {
            id,
            name,
            home_states: "home".into(),
            awake_states: "on".into(),
            meeting_states: "on".into(),
            roles: "member".into(),
            ..PersonRow::default()
        };
        db::upsert_person(&s.engine.db, &p, now).await?;
        p
    } else {
        let p = db::person(&s.engine.db, &f.person)
            .await?
            .ok_or_else(|| super::not_found("That person"))?;
        if db::is_linked(&s.engine.db, &p.id).await? {
            return Err(WebError::Status(
                StatusCode::CONFLICT,
                format!("Someone already signs in as {}.", p.name),
            ));
        }
        p
    };
    db::link_subject(&s.engine.db, &person.id, Some(&claims.sub)).await?;
    db::audit(
        &s.engine.db,
        now,
        Some(&person.id),
        "person",
        &person.id,
        &json!({ "linked_sign_in": claims.display_name() }),
    )
    .await?;
    s.logins.links.lock().unwrap().remove(&token);
    start_session(&s, &person, &claims, &next).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slugify("Dylan Starink"), "dylan-starink");
        assert_eq!(slugify("  Sam!! "), "sam");
    }
}
