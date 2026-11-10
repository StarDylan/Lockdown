//! Actions on an alarm (D58, `alarm-lifecycle.md`). Ack and All clear are
//! one click, with Undo after. The rest (under More) open a short sheet
//! that says what they'll do first. The alarm's note is edited in place.

use super::alarms::{card, Card};
use super::{not_found, render, Layout, St, User, WebError, WebResult};
use crate::db;
use crate::engine::{Action, ActionKind, Actor, ClearReason};
use crate::time::{clock_time, MINUTE};
use axum::extract::{Form, Path, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use chrono::{Duration, Local, TimeZone};
use serde::Deserialize;

pub const REASONS: [(&str, &str); 5] = [
    ("fixed", "Fixed"),
    ("false_alarm", "False alarm"),
    ("planned_work", "Planned work"),
    ("duplicate", "Duplicate"),
    ("other", "Other"),
];

pub fn reasons() -> Vec<(String, String)> {
    REASONS
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

pub(super) fn reason(code: &str) -> Option<ClearReason> {
    Some(match code {
        "fixed" => ClearReason::Fixed,
        "false_alarm" => ClearReason::FalseAlarm,
        "planned_work" => ClearReason::PlannedWork,
        "duplicate" => ClearReason::Duplicate,
        "other" => ClearReason::Other,
        _ => return None,
    })
}

/// The next 8:00 AM, local time.
fn next_8am(now_ms: i64) -> i64 {
    let now = Local
        .timestamp_millis_opt(now_ms)
        .single()
        .unwrap_or_else(Local::now);
    let mut day = now.date_naive();
    if now.time() >= chrono::NaiveTime::from_hms_opt(8, 0, 0).unwrap() {
        day += Duration::days(1);
    }
    day.and_hms_opt(8, 0, 0)
        .and_then(|t| t.and_local_timezone(Local).earliest())
        .map(|t| t.timestamp_millis())
        .unwrap_or(now_ms + 8 * 60 * MINUTE)
}

fn snooze_options(now: i64) -> Vec<(String, String)> {
    vec![
        (
            "1h".into(),
            format!("1 hour (until {})", clock_time(now + 60 * MINUTE)),
        ),
        (
            "4h".into(),
            format!("4 hours (until {})", clock_time(now + 240 * MINUTE)),
        ),
        ("8am".into(), format!("Until {}", clock_time(next_8am(now)))),
    ]
}

#[derive(askama::Template)]
#[template(path = "sheet.html")]
struct SheetPage {
    l: Layout,
    c: Card,
    crumb: String,
    slug: String,
    label: String,
    lines: Vec<String>,
    is_clear: bool,
    is_snooze: bool,
    reasons: Vec<(String, String)>,
    snooze: Vec<(String, String)>,
    error: Option<String>,
}

async fn page(
    s: &super::AppState,
    u: &User,
    id: i64,
    kind: ActionKind,
    error: Option<String>,
) -> WebResult<Html<String>> {
    let a = db::alarm(&s.engine.db, id)
        .await?
        .ok_or_else(|| not_found("That alarm"))?;
    let lines = s.engine.explain(&a, kind).await?;
    let c = card(&s.engine, &a, &u.person.id).await?;
    Ok(render(&SheetPage {
        l: u.page("alarms", format!("{} · {}", kind.label(), a.title)),
        c,
        crumb: kind.label().into(),
        slug: kind.slug().into(),
        label: kind.label().into(),
        lines,
        is_clear: kind == ActionKind::AllClear,
        is_snooze: kind == ActionKind::Snooze,
        reasons: reasons(),
        snooze: snooze_options(s.engine.clock.now()),
        error,
    }))
}

fn kind_of(slug: &str) -> WebResult<ActionKind> {
    ActionKind::from_slug(slug).ok_or_else(|| not_found("That action"))
}

pub async fn sheet(
    State(s): St,
    u: User,
    Path((id, slug)): Path<(i64, String)>,
) -> WebResult<Html<String>> {
    page(&s, &u, id, kind_of(&slug)?, None).await
}

#[derive(Deserialize)]
pub struct SheetForm {
    #[serde(default)]
    reason: String,
    #[serde(default)]
    snooze: String,
}

pub async fn act(
    State(s): St,
    u: User,
    Path((id, slug)): Path<(i64, String)>,
    Form(f): Form<SheetForm>,
) -> WebResult<Response> {
    let kind = kind_of(&slug)?;
    let now = s.engine.clock.now();
    let action = match kind {
        ActionKind::Ack => Action::Ack,
        ActionKind::Unack => Action::Unack,
        ActionKind::Snooze => Action::Snooze {
            until: match f.snooze.as_str() {
                "4h" => now + 240 * MINUTE,
                "8am" => next_8am(now),
                _ => now + 60 * MINUTE,
            },
        },
        ActionKind::EscalateNow => Action::EscalateNow,
        // The page's picker always sends one; "Other" if not.
        ActionKind::AllClear => Action::AllClear {
            reason: reason(&f.reason).unwrap_or(ClearReason::Other),
        },
        ActionKind::Reopen => Action::Reopen,
    };
    match s
        .engine
        .act(id, action, &Actor::person(&u.person.id, "hub page"))
        .await
    {
        // Ack and All clear come back with Undo.
        Ok(()) if kind.is_primary() => {
            Ok(Redirect::to(&format!("/alarms/{id}?done={slug}")).into_response())
        }
        Ok(()) => Ok(Redirect::to(&format!("/alarms/{id}")).into_response()),
        Err(e) => {
            let p = page(&s, &u, id, kind, Some(format!("{e:#}")))
                .await
                .map_err(|_| WebError::Status(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
            Ok((StatusCode::UNPROCESSABLE_ENTITY, p).into_response())
        }
    }
}

#[derive(Deserialize)]
pub struct NoteForm {
    #[serde(default)]
    note: String,
}

/// Saves the alarm's one shared note (D57).
pub async fn note(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    Form(f): Form<NoteForm>,
) -> WebResult<Response> {
    s.engine
        .act(
            id,
            Action::SetNote { note: f.note },
            &Actor::person(&u.person.id, "hub page"),
        )
        .await?;
    Ok(Redirect::to(&format!("/alarms/{id}")).into_response())
}
