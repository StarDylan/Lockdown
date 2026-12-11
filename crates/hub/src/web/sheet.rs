//! The actions on incidents, for one or many (model.md): Acknowledge, Mark
//! as triggered, Resolve, Reassign, Escalate, Snooze, Merge and, for
//! admins, Delete (V55). Buttons
//! post straight here; `GET` shows a small sheet with the action's options
//! and room for a note.

use super::auth::Layout;
use super::view::IncidentRow;
use super::{bad_request, form_values, not_found, render, St, User, WebResult};
use crate::db::{self, IncidentFilter, Person, Policy};
use crate::engine::AssignTo;
use crate::model::Status;
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::response::{IntoResponse, Redirect, Response};

/// (URL word, button label, what it does).
const ACTIONS: [(&str, &str, &str); 8] = [
    ("acknowledge", "Acknowledge", "Tells everyone you're on it. Escalation and notifications stop, and you become the only assignee."),
    ("unacknowledge", "Mark as triggered", "Puts it back to triggered. Everyone assigned is notified again from their first rule."),
    ("resolve", "Resolve", "Closes the incident and all of its alerts. If the problem comes back, a new incident opens."),
    ("reassign", "Reassign", "Replaces whoever is assigned. The incident is triggered again and the new assignees are notified."),
    ("escalate", "Escalate", "Reaches the next layer of the escalation policy now, without waiting."),
    ("snooze", "Snooze", "Leaves it acknowledged for a while, then triggers it again and notifies the assignees."),
    ("merge", "Merge", "Moves every alert into one incident and resolves the others as merged into it."),
    ("delete", "Delete", "Removes it as if it never happened: its alerts, timeline and notifications. Anyone it's still notifying is told it's resolved. This can't be undone."),
];

/// Snooze choices: (minutes, label).
pub const SNOOZES: [(i64, &str); 5] = [
    (60, "1 hour"),
    (240, "4 hours"),
    (480, "8 hours"),
    (1440, "24 hours"),
    (0, "Custom…"),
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
    rows: Vec<IncidentRow>,
    action: &'static str,
    label: &'static str,
    explain: &'static str,
    post_to: String,
    back: String,
    people: Vec<Person>,
    policies: Vec<Policy>,
    /// Other open incidents, for merging into this one.
    others: Vec<IncidentRow>,
    snoozes: [(i64, &'static str); 5],
    /// Deleting: the open ones, which must be resolved first.
    still_open: Vec<i64>,
    /// Deleting this many asks for the count to be typed (V55).
    type_count: bool,
}

/// Deleting more incidents than this asks for their count to be typed.
const MANY: usize = 10;

/// The sheet for one incident: `/incidents/{n}/{action}`.
pub async fn show(
    State(s): St,
    u: User,
    Path((n, action)): Path<(i64, String)>,
) -> WebResult<Response> {
    let back = format!("/incidents/{n}");
    sheet(&s, u, &action, &[n], format!("{back}/{action}"), back).await
}

/// The sheet for the ticked incidents: `/incidents/act/{action}?n=1&n=2`.
pub async fn show_many(
    State(s): St,
    u: User,
    Path(action): Path<String>,
    RawQuery(q): RawQuery,
) -> WebResult<Response> {
    let q = q.unwrap_or_default();
    let ns = numbers(q.as_bytes(), "n");
    let back = back_to(q.as_bytes());
    sheet(
        &s,
        u,
        &action,
        &ns,
        format!("/incidents/act/{action}"),
        back,
    )
    .await
}

async fn sheet(
    s: &super::AppState,
    u: User,
    action: &str,
    ns: &[i64],
    post_to: String,
    back: String,
) -> WebResult<Response> {
    let (action, label, explain) = find(action)?;
    if action == "delete" {
        u.require_admin()?;
    }
    let db = &s.engine.db;
    let now = s.engine.now();
    let mut rows = vec![];
    for &n in ns {
        if let Some(i) = db::incident(db, n).await? {
            rows.push(IncidentRow::new(&i, now));
        }
    }
    if rows.is_empty() {
        return Err(bad_request("Pick at least one incident."));
    }
    let others = if action == "merge" && rows.len() == 1 {
        let open = IncidentFilter {
            statuses: vec![Status::Triggered, Status::Acknowledged],
            limit: 50,
            ..IncidentFilter::default()
        };
        db::incidents(db, &open)
            .await?
            .iter()
            .filter(|i| i.number != rows[0].number)
            .map(|i| IncidentRow::new(i, now))
            .collect()
    } else {
        vec![]
    };
    let title = match rows.as_slice() {
        [one] => format!("{label} #{}", one.number),
        many => format!("{label} {} incidents", many.len()),
    };
    Ok(render(&Sheet {
        l: u.layout("incidents", title),
        action,
        label,
        explain,
        post_to,
        back,
        people: db::people(db).await?,
        policies: db::policies(db).await?,
        still_open: rows.iter().filter(|r| r.open).map(|r| r.number).collect(),
        type_count: action == "delete" && rows.len() > MANY,
        rows,
        others,
        snoozes: SNOOZES,
    }))
}

pub async fn act(
    State(s): St,
    u: User,
    Path((n, action)): Path<(i64, String)>,
    body: Bytes,
) -> WebResult<Response> {
    let mut ns = vec![n];
    ns.extend(numbers(&body, "with"));
    run(&s, &u, &action, &ns, &body).await?;
    let to = match action.as_str() {
        "delete" => "/incidents".into(),
        _ => format!("/incidents/{n}"),
    };
    Ok(Redirect::to(&to).into_response())
}

pub async fn act_many(
    State(s): St,
    u: User,
    Path(action): Path<String>,
    body: Bytes,
) -> WebResult<Response> {
    let mut ns = numbers(&body, "n");
    // For a merge, the incident that's kept goes first.
    if let Some(into) = numbers(&body, "into").first() {
        ns.retain(|n| n != into);
        ns.insert(0, *into);
    }
    run(&s, &u, &action, &ns, &body).await?;
    let back = back_to(&body);
    let to = match (action.as_str(), ns.first()) {
        ("merge", Some(n)) => format!("/incidents/{n}"),
        _ => back,
    };
    Ok(Redirect::to(&to).into_response())
}

async fn run(
    s: &super::AppState,
    u: &User,
    action: &str,
    ns: &[i64],
    body: &[u8],
) -> WebResult<()> {
    let (action, label, _) = find(action)?;
    let by = u.actor();
    let one = |name: &str| form_values(body, name).pop().unwrap_or_default();
    let note = one("note");
    let e = &s.engine;
    let r = match action {
        "acknowledge" => e.acknowledge(ns, &by, &note).await,
        "unacknowledge" => e.unacknowledge(ns, &by, &note).await,
        "resolve" => e.resolve(ns, &by, &note).await,
        "escalate" => e.escalate(ns, &by, &note).await,
        "merge" if ns.len() < 2 => {
            return Err(bad_request("Pick at least one other incident to merge."))
        }
        "merge" => e.merge(ns, &by, &note).await,
        "delete" => {
            u.require_admin()?;
            let typed = one("confirm");
            if ns.len() > MANY && typed.trim() != ns.len().to_string() {
                return Err(bad_request(format!(
                    "Type {} to delete that many incidents.",
                    ns.len()
                )));
            }
            e.delete_incidents(ns).await
        }
        "reassign" => {
            let to = match one("to").split_once(':') {
                Some(("person", id)) => id.parse().ok().map(AssignTo::Person),
                Some(("policy", id)) => id.parse().ok().map(AssignTo::Policy),
                _ => None,
            }
            .ok_or_else(|| bad_request("Pick a person or an escalation policy."))?;
            e.reassign(ns, &by, to, &note).await
        }
        _ => {
            let minutes = match one("minutes").parse::<i64>().unwrap_or(0) {
                0 => one("hours")
                    .trim()
                    .parse::<f64>()
                    .map(|h| (h * 60.0).round() as i64)
                    .unwrap_or(0),
                m => m,
            };
            e.snooze(ns, &by, minutes, &note).await
        }
    };
    r.map_err(|e| bad_request(format!("Couldn't {}: {e}.", label.to_lowercase())))?;
    Ok(())
}

fn numbers(body: &[u8], name: &str) -> Vec<i64> {
    form_values(body, name)
        .iter()
        .filter_map(|n| n.parse().ok())
        .collect()
}

fn back_to(body: &[u8]) -> String {
    form_values(body, "back")
        .pop()
        .filter(|b| b.starts_with("/incidents"))
        .unwrap_or_else(|| "/incidents".into())
}
