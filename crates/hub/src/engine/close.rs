//! A source acknowledging or resolving an alert, and a grouped alert
//! raising its incident's urgency and priority (model.md).

use super::event::{ignored, result, IngestError, IngestResult, Outcome};
use super::status::set_status;
use super::{log, status_of, Actor, Tx};
use crate::db::{self, Service};
use crate::model::{Action, Priority, Status, Urgency};
use crate::time::Millis;

/// A grouped alert raises the incident's urgency and priority, never lowers them.
pub(super) async fn raise(
    tx: &mut Tx<'_>,
    n: i64,
    u: Urgency,
    p: Option<Priority>,
    now: Millis,
) -> anyhow::Result<()> {
    let (cur_u, cur_p): (String, Option<i64>) =
        sqlx::query_as("SELECT urgency, priority FROM incidents WHERE number = ?")
            .bind(n)
            .fetch_one(&mut **tx)
            .await?;
    let cur_u = Urgency::parse(&cur_u).unwrap_or(Urgency::High);
    let cur_p = Priority::from_db(cur_p);
    let (new_u, new_p) = (cur_u.max(u), Priority::worst(cur_p, p));
    if new_u != cur_u {
        sqlx::query("UPDATE incidents SET urgency = ? WHERE number = ?")
            .bind(new_u.as_str())
            .bind(n)
            .execute(&mut **tx)
            .await?;
        log(
            tx,
            n,
            now,
            "urgency",
            None,
            "Urgency raised to high by a new alert",
            None,
        )
        .await?;
    }
    if new_p != cur_p {
        let label = new_p.map(|p| p.label()).unwrap_or_default();
        sqlx::query("UPDATE incidents SET priority = ? WHERE number = ?")
            .bind(new_p.map(|p| p.0))
            .bind(n)
            .execute(&mut **tx)
            .await?;
        log(
            tx,
            n,
            now,
            "priority",
            None,
            &format!("Priority raised to {label} by a new alert"),
            None,
        )
        .await?;
    }
    Ok(())
}

/// `acknowledge` and `resolve` from a source.
pub(super) async fn close(
    tx: &mut Tx<'_>,
    service: &Service,
    actor: &Actor,
    action: Action,
    dedup: &str,
    now: Millis,
) -> Result<IngestResult, IngestError> {
    let Some(a) = db::open_alert(&mut **tx, service.id, dedup).await? else {
        return Ok(ignored(dedup, "no triggered alert has this dedup key"));
    };
    let n = a.incident;
    let status = status_of(tx, n).await?.unwrap_or(Status::Resolved);
    let who = actor.name().to_string();
    if action == Action::Acknowledge {
        if status != Status::Triggered {
            return Ok(IngestResult {
                reason: Some("the incident isn't triggered"),
                ..result(Outcome::Ignored, dedup, Some(a.id), Some(n))
            });
        }
        set_status(tx, n, Status::Acknowledged, actor, now).await?;
        log(
            tx,
            n,
            now,
            "acknowledged",
            None,
            &format!("Acknowledged by {who}"),
            None,
        )
        .await?;
        return Ok(result(Outcome::Acknowledged, dedup, Some(a.id), Some(n)));
    }
    sqlx::query(
        "UPDATE alerts SET status = 'resolved', resolved_at = ?, last_event_at = ? WHERE id = ?",
    )
    .bind(now)
    .bind(now)
    .bind(a.id)
    .execute(&mut **tx)
    .await?;
    log(
        tx,
        n,
        now,
        "alert_resolved",
        None,
        &format!("Alert resolved by {who}: {}", a.title),
        None,
    )
    .await?;
    let still: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM alerts WHERE incident = ? AND status = 'triggered'",
    )
    .bind(n)
    .fetch_one(&mut **tx)
    .await?;
    if still == 0 && status != Status::Resolved {
        set_status(tx, n, Status::Resolved, actor, now).await?;
        let text = format!("Resolved by {who}: every alert has resolved");
        log(tx, n, now, "resolved", None, &text, None).await?;
    }
    Ok(result(Outcome::Resolved, dedup, Some(a.id), Some(n)))
}
