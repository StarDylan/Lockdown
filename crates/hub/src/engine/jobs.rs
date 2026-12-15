//! The timer loop: every timer is a row in `jobs` (V22), so a restart loses
//! none. Each job checks the incident is still where it expects before it
//! acts, so a late or doubled job does nothing.

use super::deliver::Pending;
use super::escalate::{next_layer, reach, routing, start, Routing};
use super::outside::NoticeEvent;
use super::status::set_status;
use super::{log, Actor, Engine, Tx};
use crate::model::Status;
use crate::time::{Millis, MINUTE};
use anyhow::Result;
use sqlx::FromRow;
use std::sync::Arc;
use std::time::Duration;

/// A timer. Jobs carry the incident's epoch (and for escalation its
/// esc_step, for rules the assignee's round) and do nothing if those moved on.
#[derive(Debug, Clone, Default)]
pub(super) struct Job {
    pub kind: &'static str,
    pub due: Millis,
    pub incident: i64,
    pub epoch: i64,
    pub esc_step: i64,
    pub person: Option<i64>,
    pub rule: Option<i64>,
    pub round: i64,
}

pub(super) async fn add_job(tx: &mut Tx<'_>, j: Job) -> Result<()> {
    sqlx::query(
        "INSERT INTO jobs (due_at, kind, incident, epoch, esc_step, person_id, rule_id, round)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(j.due)
    .bind(j.kind)
    .bind(j.incident)
    .bind(j.epoch)
    .bind(j.esc_step)
    .bind(j.person)
    .bind(j.rule)
    .bind(j.round)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[derive(Debug, FromRow)]
struct JobRow {
    kind: String,
    incident: i64,
    epoch: i64,
    esc_step: i64,
    person_id: Option<i64>,
    rule_id: Option<i64>,
    round: i64,
}

impl Engine {
    /// Runs every job that's due, and checks what's held for presence,
    /// until nothing more happens. Returns how many ran.
    pub async fn run_due(&self) -> Result<usize> {
        let mut ran = 0;
        loop {
            let (count, pending, closed) = self.run_batch().await?;
            self.send_all(pending).await?;
            self.follow_up(&closed).await?;
            let resolved: Vec<i64> = closed
                .iter()
                .filter(|(_, e)| *e == NoticeEvent::Resolved)
                .map(|(n, _)| *n)
                .collect();
            self.tell_resolved(&resolved, None).await?;
            // Held people and rules, which can add jobs due now.
            let released = self.run_holds().await?;
            if count + released == 0 {
                return Ok(ran);
            }
            ran += count + released;
        }
    }

    async fn run_batch(&self) -> Result<(usize, Vec<Pending>, Vec<(i64, NoticeEvent)>)> {
        let _w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let jobs: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT id, incident FROM jobs WHERE due_at <= ? ORDER BY due_at, id LIMIT 100",
        )
        .bind(now)
        .fetch_all(&mut *tx)
        .await?;
        let (mut pending, mut closed, mut touched) = (vec![], vec![], vec![]);
        for &(id, _) in &jobs {
            let job: JobRow = sqlx::query_as(
                "DELETE FROM jobs WHERE id = ?
                 RETURNING kind, incident, epoch, esc_step, person_id, rule_id, round",
            )
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
            let Some(r) = routing(&mut tx, job.incident).await? else {
                continue;
            };
            let n = job.incident;
            match self.run_job(&mut tx, &job, &r, now).await? {
                Ran::Nothing => continue,
                Ran::Did => {}
                Ran::Send(p) => pending.extend(p),
                Ran::Closed(e) => closed.push((n, e)),
            }
            touched.push(n);
        }
        tx.commit().await?;
        self.announce(touched);
        Ok((jobs.len(), pending, closed))
    }

    async fn run_job(&self, tx: &mut Tx<'_>, j: &JobRow, r: &Routing, now: Millis) -> Result<Ran> {
        let n = r.number;
        let status = r.status.as_str();
        let current = j.epoch == r.epoch;
        let system = Actor::Source("Lockdown".into());
        match j.kind.as_str() {
            "start" if current && status == "triggered" && !r.started => {
                start(tx, r, now).await?;
            }
            "escalate" if current && j.esc_step == r.esc_step && status == "triggered" => {
                let Some((layer, cycle)) = next_layer(tx, r).await? else {
                    return Ok(Ran::Nothing);
                };
                let delay = crate::db::layers(&mut **tx, r.policy_id.unwrap_or(0))
                    .await?
                    .get(r.layer as usize)
                    .map_or(0, |l| l.delay_min);
                let text = if cycle > r.cycle {
                    format!("Escalation repeated from layer 1 (repeat {cycle})")
                } else {
                    format!("Escalated to layer {}", layer + 1)
                };
                let why = format!(
                    "Nobody acknowledged within {delay} minutes of reaching layer {}.",
                    r.layer + 1
                );
                log(tx, n, now, "escalated", None, &text, Some(&why)).await?;
                reach(tx, r, layer, cycle, now).await?;
            }
            "rule" if current && status == "triggered" => {
                let (Some(p), Some(rule)) = (j.person_id, j.rule_id) else {
                    return Ok(Ran::Nothing);
                };
                let round: Option<i64> = sqlx::query_scalar(
                    "SELECT round FROM incident_assignees WHERE incident = ? AND person_id = ?",
                )
                .bind(n)
                .bind(p)
                .fetch_optional(&mut **tx)
                .await?;
                if round != Some(j.round) {
                    return Ok(Ran::Nothing);
                }
                return Ok(Ran::Send(
                    self.plan_rule(tx, r, p, rule, j.round, now).await?,
                ));
            }
            "ack_timeout" if current && status == "acknowledged" => {
                let text = format!(
                    "Back to triggered: not resolved within the {}-minute ack timeout",
                    r.ack_timeout_min
                );
                log(tx, n, now, "unacknowledged", None, &text, None).await?;
                set_status(tx, n, Status::Triggered, &system, now).await?;
            }
            "snooze_end" if current && status == "acknowledged" => {
                log(
                    tx,
                    n,
                    now,
                    "unacknowledged",
                    None,
                    "Snooze ended: back to triggered",
                    None,
                )
                .await?;
                set_status(tx, n, Status::Triggered, &system, now).await?;
            }
            "auto_resolve" if status != "resolved" && r.auto_resolve_min > 0 => {
                let last: Millis = sqlx::query_scalar(
                    "SELECT COALESCE(MAX(last_event_at), 0) FROM alerts WHERE incident = ?",
                )
                .bind(n)
                .fetch_one(&mut **tx)
                .await?;
                if last + r.auto_resolve_min * MINUTE > now {
                    // A newer event set its own, later timer.
                    return Ok(Ran::Nothing);
                }
                set_status(tx, n, Status::Resolved, &system, now).await?;
                let text = format!(
                    "Resolved automatically: no new events for {} minutes",
                    r.auto_resolve_min
                );
                log(tx, n, now, "resolved", None, &text, None).await?;
                return Ok(Ran::Closed(NoticeEvent::Resolved));
            }
            _ => return Ok(Ran::Nothing),
        }
        Ok(Ran::Did)
    }

    /// Wakes the timer loop early, e.g. after a new incident.
    pub(super) fn kick(&self) {
        self.wake.notify_one();
    }
}

enum Ran {
    Nothing,
    Did,
    Send(Vec<Pending>),
    Closed(NoticeEvent),
}

/// The hub's timer loop: runs due jobs every second, or sooner when kicked.
pub async fn run_timers(engine: Arc<Engine>) {
    loop {
        if let Err(e) = engine.run_due().await {
            tracing::error!("running timers: {e:#}");
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            _ = engine.wake.notified() => {}
        }
    }
}
