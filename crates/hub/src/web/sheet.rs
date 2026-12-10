//! Acknowledge, Mark as triggered and Resolve. The buttons post straight
//! here; `GET` shows a small confirm sheet with room for a note.

use super::auth::Layout;
use super::view::IncidentRow;
use super::{not_found, render, St, User, WebResult};
use crate::db;
use askama::Template;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;

/// (URL word, button label, what it does).
const ACTIONS: [(&str, &str, &str); 3] = [
    ("acknowledge", "Acknowledge", "Tells everyone you're on it."),
    ("unacknowledge", "Mark as triggered", "Puts it back to triggered, as if nobody had acknowledged it."),
    ("resolve", "Resolve", "Closes the incident and all of its alerts. If the problem comes back, a new incident opens."),
];

fn find(action: &str) -> WebResult<(&'static str, &'static str, &'static str)> {
    ACTIONS
        .iter()
        .copied()
        .find(|a| a.0 == action)
        .ok_or_else(|| not_found("such action"))
}

#[derive(Template)]
#[template(path = "sheet.html")]
struct Sheet {
    l: Layout,
    i: IncidentRow,
    action: &'static str,
    label: &'static str,
    explain: &'static str,
}

pub async fn show(
    State(s): St,
    u: User,
    Path((n, action)): Path<(i64, String)>,
) -> WebResult<Response> {
    let (action, label, explain) = find(&action)?;
    let inc = db::incident(&s.engine.db, n)
        .await?
        .ok_or_else(|| not_found(&format!("incident #{n}")))?;
    let i = IncidentRow::new(&inc, s.engine.now());
    Ok(render(&Sheet {
        l: u.layout("incidents", format!("{label} #{n}")),
        i,
        action,
        label,
        explain,
    }))
}

#[derive(Deserialize, Default)]
pub struct ActForm {
    #[serde(default)]
    note: String,
}

pub async fn act(
    State(s): St,
    u: User,
    Path((n, action)): Path<(i64, String)>,
    Form(f): Form<ActForm>,
) -> WebResult<Response> {
    let (action, _, _) = find(&action)?;
    let by = u.actor();
    match action {
        "acknowledge" => s.engine.acknowledge(&[n], &by, &f.note).await?,
        "unacknowledge" => s.engine.unacknowledge(&[n], &by, &f.note).await?,
        _ => s.engine.resolve(&[n], &by, &f.note).await?,
    };
    Ok(Redirect::to(&format!("/incidents/{n}")).into_response())
}
