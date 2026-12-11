//! A source acknowledging or resolving an alert, and a grouped alert
//! raising its incident's urgency (model.md).

use super::event::{ignored, result, IngestError, IngestResult, Outcome};
use super::outside::NoticeEvent;
use super::status::set_status;
use super::{log, status_of, Actor, Engine, Tx};
use crate::db::{self, Service};
use crate::model::{Action, Status, Urgency};
use crate::time::Millis;

/// A grouped or merged alert raises the incident's urgency, never lowers it.
pub(super) async fn raise(tx: &mut Tx<'_>, n: i64, u: Urgency, now: Millis) -> anyhow::Result<()> {
    let cur: String = sqlx::query_scalar("SELECT urgency FROM incidents WHERE number = ?")
        .bind(n)
        .fetch_one(&mut **tx)
        .await?;
    let cur = Urgency::parse(&cur).unwrap_or(Urgency::Urgent);
    if u > cur {
        sqlx::query("UPDATE incidents SET urgency = ? WHERE number = ?")
            .bind(u.as_str())
            .bind(n)
            .execute(&mut **tx)
            .await?;
        let text = format!("Urgency raised to {} by a new alert", u.label());
        log(tx, n, now, "urgency", None, &text, None).await?;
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

impl Engine {
    /// After an acknowledge or resolve, tells every contact method that was
    /// reached, so desktops close the alert, pushes clear and scripts run
    /// again with the new event. Results aren't logged.
    pub(super) async fn follow_up(&self, incidents: &[(i64, NoticeEvent)]) -> anyhow::Result<()> {
        for &(n, event) in incidents {
            let Some(i) = db::incident(&self.db, n).await? else {
                continue;
            };
            let reached: Vec<(i64, String)> = sqlx::query_as(
                "SELECT DISTINCT d.contact_method_id, p.name FROM deliveries d
                 JOIN people p ON p.id = d.person_id
                 WHERE d.incident = ? AND d.result = 'sent' AND d.contact_method_id IS NOT NULL",
            )
            .bind(n)
            .fetch_all(&self.db)
            .await?;
            for (mid, person) in reached {
                if let Some(m) = db::contact_method(&self.db, mid).await? {
                    let notice = self.notice(&i, event, &person, "");
                    let sent = self.notifier.send(&m, &notice).await;
                    tracing::debug!(incident = n, method = m.id, ?sent, "follow-up");
                }
            }
        }
        Ok(())
    }
}
