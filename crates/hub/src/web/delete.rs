//! Deleting what people made, as if it never existed (V55): services,
//! people, maintenance windows and notes. Incidents are deleted from their
//! action sheet (`sheet.rs`), one or many at a time.
//!
//! Services and people get a confirm page that counts what goes with them.
//! Where history goes (a service's incidents), the name must be typed too.

use super::auth::Layout;
use super::{bad_request, form_values, not_found, render, St, User, WebResult};
use crate::db::{self, Count};
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};

#[derive(Template)]
#[template(path = "delete_confirm.html")]
struct Confirm {
    l: Layout,
    /// "Services" and its link, for the crumbs and Cancel.
    up: (&'static str, String),
    back: String,
    post_to: String,
    goes: Vec<Count>,
    /// What's kept, in a sentence.
    stays: String,
    /// Why it can't be deleted yet; the button is hidden.
    blocked: Option<String>,
    /// The name to type, when history goes with it.
    type_to_confirm: Option<String>,
    error: Option<String>,
}

fn typed(body: &[u8]) -> String {
    form_values(body, "confirm").pop().unwrap_or_default()
}

async fn service_page(
    s: &super::AppState,
    u: &User,
    id: i64,
    error: Option<String>,
) -> WebResult<(Confirm, bool)> {
    let db = &s.engine.db;
    let svc = db::service(db, id)
        .await?
        .ok_or_else(|| not_found("such service"))?;
    let goes = db::service_footprint(db, id).await?;
    let open = db::open_incidents_of(db, id).await?;
    let blocked = (!open.is_empty()).then(|| {
        let list: Vec<String> = open.iter().map(|(n, t)| format!("#{n} {t}")).collect();
        format!(
            "Resolve its open incidents first: {}. Only resolved incidents can be deleted.",
            list.join(", ")
        )
    });
    let has_history = goes.iter().any(|c| c.what.starts_with("incident"));
    let page = Confirm {
        l: u.layout("services", format!("Delete {}", svc.name)),
        up: ("Services", "/services".into()),
        back: format!("/services/{id}/settings"),
        post_to: format!("/services/{id}/delete"),
        goes,
        stays: "Escalation policies and people aren't touched. Maintenance windows that also \
                covered other services stay, without this one."
            .into(),
        blocked,
        type_to_confirm: has_history.then(|| svc.name.clone()),
        error,
    };
    Ok((page, has_history))
}

pub async fn service_form(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    u.require_admin()?;
    Ok(render(&service_page(&s, &u, id, None).await?.0))
}

/// A service, with its incidents, alerts, integrations and keys (admins).
pub async fn service(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    body: Bytes,
) -> WebResult<Response> {
    u.require_admin()?;
    let (page, has_history) = service_page(&s, &u, id, None).await?;
    let name = page.type_to_confirm.clone().unwrap_or_default();
    if has_history && typed(&body).trim() != name {
        let error = Some(format!("Type {name} exactly to delete it and its history."));
        return Ok(render(&service_page(&s, &u, id, error).await?.0));
    }
    s.engine
        .delete_service(id)
        .await
        .map_err(|e| bad_request(format!("Couldn't delete the service: {e}.")))?;
    Ok(Redirect::to("/services").into_response())
}

pub async fn person_form(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    u.require_admin()?;
    if id == u.person.id {
        return Err(bad_request("You can't delete yourself. Another admin can."));
    }
    let db = &s.engine.db;
    let p = db::people(db)
        .await?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| not_found("such person"))?;
    let lines = db::person_lines(db, id).await?;
    let mut stays =
        String::from("Incident timelines keep what they did and wrote, no longer linked to them.");
    if lines > 0 {
        stays = format!("{stays} ({lines} timeline lines.)");
    }
    stays.push_str(" If they sign in again, they start over as a new person.");
    Ok(render(&Confirm {
        l: u.layout("people", format!("Delete {}", p.name)),
        up: ("People", "/people".into()),
        back: format!("/people/{id}"),
        post_to: format!("/people/{id}/delete"),
        goes: db::person_footprint(db, id).await?,
        stays,
        blocked: None,
        type_to_confirm: None,
        error: None,
    }))
}

/// A person and everything that's theirs (admins, and not themselves).
pub async fn person(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    u.require_admin()?;
    if id == u.person.id {
        return Err(bad_request("You can't delete yourself. Another admin can."));
    }
    let computers = s
        .engine
        .delete_person(id)
        .await
        .map_err(|e| bad_request(format!("Couldn't delete them: {e}.")))?;
    for c in &computers {
        s.agents.unpaired(c);
    }
    // Their presence entities are no longer watched.
    s.ha.refresh_watch().await?;
    Ok(Redirect::to("/people").into_response())
}

/// A maintenance window and what it held back. Anyone can, as anyone can
/// start or end one (V29).
pub async fn window(State(s): St, _u: User, Path(id): Path<i64>) -> WebResult<Response> {
    db::delete_window(&s.engine.db, id).await?;
    Ok(Redirect::to("/maintenance").into_response())
}

/// A note, by the person who wrote it.
pub async fn note(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    let n = s
        .engine
        .delete_note(id, &u.actor())
        .await
        .map_err(|e| bad_request(e.to_string()))?;
    Ok(Redirect::to(&format!("/incidents/{n}#timeline")).into_response())
}
