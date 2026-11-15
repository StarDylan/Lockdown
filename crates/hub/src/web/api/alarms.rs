//! `/api/v1/alarms`: the list, one alarm, its actions and its note.

use super::{iso, level_json, ApiError, ApiResult, ApiUser, St};
use crate::db::{self, AlarmRow};
use crate::engine::{Action, ActionKind};
use crate::time::{clock_time, MINUTE};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

/// One alarm as JSON. `full` adds its timeline.
pub(super) async fn view(
    s: &super::AppState,
    a: &AlarmRow,
    u: &ApiUser,
    full: bool,
) -> ApiResult<Value> {
    let e = &s.engine;
    let acks: Vec<Value> = db::acks(&e.db, a.id)
        .await?
        .into_iter()
        .map(|(p, at)| json!({ "person": p, "at": iso(at) }))
        .collect();
    let reached: Vec<Value> = db::alarm_people(&e.db, a.id)
        .await?
        .into_iter()
        .map(|(p, layer)| json!({ "person": p, "layer": layer }))
        .collect();
    let next_layer = match e.next_layer_due(a.id).await? {
        Some((n, due)) if a.state == "triggered" => json!({ "layer": n, "at": iso(due) }),
        _ => Value::Null,
    };
    let mut actions: Vec<&str> = e
        .allowed_actions(a, &u.person.id)
        .await?
        .into_iter()
        .map(ActionKind::slug)
        .collect();
    // An alarm raised through the API ends when the API says so (D61).
    if a.is_from_api() && (a.is_active() || a.source_firing) {
        actions.push("resolve");
    }
    let mut v = json!({
        "id": a.id,
        "title": a.title,
        "level": level_json(a.level),
        "state": a.state,
        "held": a.held,
        "drill": a.is_drill,
        "source": match a.outside_source() {
            Some(s) => s.label(),
            None if a.is_drill => "drill",
            None => "grafana",
        },
        "kind": a.kind,
        "policy": a.policy,
        "layer": a.current_layer,
        "next_layer": next_layer,
        "fired_at": iso(a.fired_at),
        "fired_at_text": clock_time(a.fired_at),
        "acknowledged_at": a.first_acked_at.map(iso),
        "resolved_at": a.resolved_at.map(iso),
        "resolved_by": a.resolved_by,
        "person": a.person,
        "backup": a.backup,
        "note": a.note,
        "acks": acks,
        "reached": reached,
        "actions": actions,
        "labels": a.labels(),
        "annotations": serde_json::from_str::<Value>(&a.annotations_json).unwrap_or_default(),
        "url": format!("{}/alarms/{}", s.public_url, a.id),
    });
    if full {
        let timeline: Vec<Value> = db::alarm_events(&e.db, a.id)
            .await?
            .into_iter()
            .map(|ev| {
                let data: Value = ev
                    .data_json
                    .as_deref()
                    .and_then(|d| serde_json::from_str(d).ok())
                    .unwrap_or_default();
                json!({
                    "at": iso(ev.at),
                    "person": ev.actor_person_id,
                    "action": ev.action,
                    "text": super::super::alarm::event_text(&ev.action, &data, ev.reason.as_deref()),
                    "note": ev.note,
                })
            })
            .collect();
        v["timeline"] = Value::Array(timeline);
    }
    Ok(v)
}

async fn find(s: &super::AppState, id: i64) -> ApiResult<AlarmRow> {
    db::alarm(&s.engine.db, id)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("no alarm {id}")))
}

#[derive(Deserialize)]
pub struct ListQuery {
    /// Include resolved alarms (newest first) instead of only active ones.
    #[serde(default)]
    resolved: bool,
    limit: Option<i64>,
}

pub async fn list(State(s): St, u: ApiUser, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    let rows = if q.resolved {
        db::recent_alarms(&s.engine.db, q.limit.unwrap_or(50).clamp(1, 500)).await?
    } else {
        db::active_alarms(&s.engine.db).await?
    };
    let mut out = vec![];
    for a in &rows {
        out.push(view(&s, a, &u, false).await?);
    }
    Ok(Json(json!({ "alarms": out })))
}

pub async fn one(State(s): St, u: ApiUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let a = find(&s, id).await?;
    Ok(Json(view(&s, &a, &u, true).await?))
}

#[derive(Deserialize, Default)]
struct ActBody {
    /// All clear: fixed, false_alarm, planned_work, duplicate or other.
    reason: Option<String>,
    /// Snooze: how long, 1 to 1440 minutes (default 60).
    minutes: Option<i64>,
}

/// `POST /api/v1/alarms/{id}/{action}`: ack, unack, snooze, escalate,
/// all-clear or reopen, with the same rules as the page's buttons.
pub async fn act(
    State(s): St,
    u: ApiUser,
    Path((id, slug)): Path<(i64, String)>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    let kind = ActionKind::from_slug(&slug).ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            format!("no action {slug:?}: use ack, unack, snooze, escalate, all-clear or reopen"),
        )
    })?;
    let b: ActBody = if body.iter().all(u8::is_ascii_whitespace) {
        ActBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::bad(format!("bad JSON body: {e}")))?
    };
    find(&s, id).await?;
    let action = match kind {
        ActionKind::Ack => Action::Ack,
        ActionKind::Unack => Action::Unack,
        ActionKind::Snooze => {
            let m = b.minutes.unwrap_or(60);
            if !(1..=1440).contains(&m) {
                return Err(ApiError::bad("minutes must be from 1 to 1440"));
            }
            Action::Snooze {
                until: s.engine.clock.now() + m * MINUTE,
            }
        }
        ActionKind::EscalateNow => Action::EscalateNow,
        ActionKind::AllClear => {
            let code = b.reason.as_deref().unwrap_or("other");
            Action::AllClear {
                reason: super::super::sheet::reason(code).ok_or_else(|| {
                    ApiError::bad(format!(
                        "no reason {code:?}: use fixed, false_alarm, planned_work, duplicate or other"
                    ))
                })?,
            }
        }
        ActionKind::Reopen => Action::Reopen,
    };
    s.engine
        .act(id, action, &u.actor())
        .await
        .map_err(|e| ApiError::new(StatusCode::CONFLICT, format!("{e:#}")))?;
    let a = find(&s, id).await?;
    Ok(Json(view(&s, &a, &u, false).await?))
}

#[derive(Deserialize)]
pub struct NoteBody {
    note: String,
}

/// `PUT /api/v1/alarms/{id}/note`: replaces the shared note (D57).
pub async fn note(
    State(s): St,
    u: ApiUser,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    let b: NoteBody = serde_json::from_slice(&body)
        .map_err(|e| ApiError::bad(format!("expected {{\"note\": \"...\"}}: {e}")))?;
    find(&s, id).await?;
    s.engine
        .act(id, Action::SetNote { note: b.note }, &u.actor())
        .await
        .map_err(|e| ApiError::new(StatusCode::CONFLICT, format!("{e:#}")))?;
    let a = find(&s, id).await?;
    Ok(Json(view(&s, &a, &u, false).await?))
}
