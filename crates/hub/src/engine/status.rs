//! Moving an incident between statuses, with what each move does to
//! escalation: acknowledging stops it, un-acknowledging restarts it, and
//! resolving ends it (model.md, notifications.md).

use super::escalate::{add_job, restart, routing, Job};
use super::hold::drop_holds;
use super::{Actor, Tx};
use crate::model::Status;
use crate::time::{Millis, MINUTE};
use anyhow::Result;

/// Moves an incident to a new status. Every move starts a new epoch, so any
/// timer set before it does nothing. Resolving also resolves the
/// incident's alerts that are still triggered. Acknowledging or resolving
/// lets go of anyone held for their presence.
pub(super) async fn set_status(
    tx: &mut Tx<'_>,
    number: i64,
    to: Status,
    by: &Actor,
    at: Millis,
) -> Result<()> {
    if to != Status::Triggered {
        drop_holds(tx, number).await?;
    }
    match to {
        Status::Acknowledged => {
            sqlx::query(
                "UPDATE incidents SET status = 'acknowledged', acknowledged_at = ?, acknowledged_by = ?,
                   epoch = epoch + 1, next_escalation_at = NULL, snoozed_until = NULL
                 WHERE number = ?",
            )
            .bind(at)
            .bind(by.person_id())
            .bind(number)
            .execute(&mut **tx)
            .await?;
            // Whoever acknowledges becomes the only assignee.
            if let Some(p) = by.person_id() {
                sqlx::query("DELETE FROM incident_assignees WHERE incident = ? AND person_id != ?")
                    .bind(number)
                    .bind(p)
                    .execute(&mut **tx)
                    .await?;
                sqlx::query(
                    "INSERT OR IGNORE INTO incident_assignees (incident, person_id, assigned_at)
                     VALUES (?, ?, ?)",
                )
                .bind(number)
                .bind(p)
                .bind(at)
                .execute(&mut **tx)
                .await?;
            }
            if let Some(r) = routing(tx, number).await? {
                if r.ack_timeout_min > 0 {
                    let job = Job {
                        kind: "ack_timeout",
                        due: at + r.ack_timeout_min * MINUTE,
                        incident: number,
                        epoch: r.epoch,
                        ..Job::default()
                    };
                    add_job(tx, job).await?;
                }
            }
        }
        Status::Triggered => {
            sqlx::query(
                "UPDATE incidents SET status = 'triggered', acknowledged_at = NULL, acknowledged_by = NULL,
                   epoch = epoch + 1, snoozed_until = NULL
                 WHERE number = ?",
            )
            .bind(number)
            .execute(&mut **tx)
            .await?;
            restart(tx, number, at).await?;
        }
        Status::Resolved => {
            sqlx::query(
                "UPDATE incidents SET status = 'resolved', resolved_at = ?, epoch = epoch + 1,
                   next_escalation_at = NULL, snoozed_until = NULL
                 WHERE number = ?",
            )
            .bind(at)
            .bind(number)
            .execute(&mut **tx)
            .await?;
            sqlx::query(
                "UPDATE alerts SET status = 'resolved', resolved_at = ?
                 WHERE incident = ? AND status = 'triggered'",
            )
            .bind(at)
            .bind(number)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}
