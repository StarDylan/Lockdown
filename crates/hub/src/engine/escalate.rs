//! Escalation: assigning a policy's layers, starting each assignee's rules,
//! and the timers that move it on (notifications.md).

use super::{log, Tx};
use crate::db;
use crate::model::Urgency;
use crate::time::{Millis, MINUTE};
use anyhow::Result;
use sqlx::FromRow;

/// Where an incident's escalation stands, with its service's timing settings.
#[derive(Debug, Clone, FromRow)]
pub(super) struct Routing {
    pub number: i64,
    pub status: String,
    pub urgency: String,
    pub policy_id: Option<i64>,
    pub layer: i64,
    pub cycle: i64,
    pub epoch: i64,
    pub esc_step: i64,
    pub started: bool,
    pub ack_timeout_min: i64,
    pub trigger_delay_min: i64,
    pub auto_resolve_min: i64,
}

pub(super) async fn routing(tx: &mut Tx<'_>, n: i64) -> Result<Option<Routing>> {
    Ok(sqlx::query_as(
        "SELECT i.number, i.status, i.urgency, i.policy_id, i.layer, i.cycle, i.epoch, i.esc_step,
           i.started, s.ack_timeout_min, s.trigger_delay_min, s.auto_resolve_min
         FROM incidents i JOIN services s ON s.id = i.service_id WHERE i.number = ?",
    )
    .bind(n)
    .fetch_optional(&mut **tx)
    .await?)
}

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

/// A new incident: take the service's policy, then start now or after the
/// trigger delay, and set the auto-resolve timer.
pub(super) async fn begin(tx: &mut Tx<'_>, n: i64, now: Millis) -> Result<()> {
    sqlx::query(
        "UPDATE incidents SET policy_id = (SELECT policy_id FROM services WHERE id = incidents.service_id)
         WHERE number = ?",
    )
    .bind(n)
    .execute(&mut **tx)
    .await?;
    let Some(r) = routing(tx, n).await? else {
        return Ok(());
    };
    auto_resolve_timer(tx, &r, now).await?;
    if r.trigger_delay_min > 0 {
        let due = now + r.trigger_delay_min * MINUTE;
        let job = Job {
            kind: "start",
            due,
            incident: n,
            epoch: r.epoch,
            ..Job::default()
        };
        return add_job(tx, job).await;
    }
    start(tx, &r, now).await
}

pub(super) async fn auto_resolve_timer(tx: &mut Tx<'_>, r: &Routing, now: Millis) -> Result<()> {
    if r.auto_resolve_min > 0 {
        let job = Job {
            kind: "auto_resolve",
            due: now + r.auto_resolve_min * MINUTE,
            incident: r.number,
            epoch: r.epoch,
            ..Job::default()
        };
        add_job(tx, job).await?;
    }
    Ok(())
}

/// Assigns layer 1, or notes that there's no policy.
pub(super) async fn start(tx: &mut Tx<'_>, r: &Routing, now: Millis) -> Result<()> {
    sqlx::query("UPDATE incidents SET started = 1 WHERE number = ?")
        .bind(r.number)
        .execute(&mut **tx)
        .await?;
    if r.policy_id.is_none() {
        let text = "Nobody assigned: the service has no escalation policy";
        return log(tx, r.number, now, "assigned", None, text, None).await;
    }
    reach(tx, r, 0, 0, now).await
}

/// Puts the incident back to triggered: everyone assigned starts their rules
/// again, and escalation carries on from the layer it had reached.
pub(super) async fn restart(tx: &mut Tx<'_>, n: i64, now: Millis) -> Result<()> {
    let Some(r) = routing(tx, n).await? else {
        return Ok(());
    };
    if !r.started {
        return start(tx, &r, now).await;
    }
    let assignees = db::assignees(&mut **tx, n).await?;
    if assignees.is_empty() && r.policy_id.is_some() {
        return reach(tx, &r, 0, 0, now).await;
    }
    for a in assignees {
        restart_rules(tx, &r, a.person_id, now).await?;
    }
    schedule_next(tx, &r, r.esc_step, now).await
}

/// Reaches one layer: its people are assigned (earlier assignees stay, V14)
/// and their rules start; then the next escalation is timed.
pub(super) async fn reach(
    tx: &mut Tx<'_>,
    r: &Routing,
    layer: i64,
    cycle: i64,
    now: Millis,
) -> Result<()> {
    let Some(pid) = r.policy_id else {
        return Ok(());
    };
    let Some(policy) = db::policy(&mut **tx, pid).await? else {
        return Ok(());
    };
    let layers = db::layers(&mut **tx, pid).await?;
    let Some(l) = layers.get(layer as usize) else {
        let text = format!("Nobody assigned: {} has no layers", policy.name);
        return log(tx, r.number, now, "assigned", None, &text, None).await;
    };
    let step = r.esc_step + 1;
    sqlx::query("UPDATE incidents SET layer = ?, cycle = ?, esc_step = ? WHERE number = ?")
        .bind(layer)
        .bind(cycle)
        .bind(step)
        .bind(r.number)
        .execute(&mut **tx)
        .await?;
    let people: Vec<(i64, String)> = if l.everyone {
        db::people(&mut **tx)
            .await?
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect()
    } else {
        l.people.clone()
    };
    let r = Routing {
        layer,
        cycle,
        esc_step: step,
        ..r.clone()
    };
    let at = format!("layer {} of {}", layer + 1, policy.name);
    for (id, name) in &people {
        let new = sqlx::query(
            "INSERT OR IGNORE INTO incident_assignees (incident, person_id, assigned_at) VALUES (?, ?, ?)",
        )
        .bind(r.number)
        .bind(id)
        .bind(now)
        .execute(&mut **tx)
        .await?
        .rows_affected()
            > 0;
        let text = if new {
            format!("Assigned to {name} by {at}")
        } else {
            format!("Notifying {name} again: {at}")
        };
        log(tx, r.number, now, "assigned", None, &text, None).await?;
        restart_rules(tx, &r, *id, now).await?;
    }
    if people.is_empty() {
        let text = format!("Nobody to assign on {at}");
        log(tx, r.number, now, "assigned", None, &text, None).await?;
    }
    schedule_next(tx, &r, step, now).await
}

/// Times the next escalation from the current layer, if there is one.
async fn schedule_next(tx: &mut Tx<'_>, r: &Routing, step: i64, now: Millis) -> Result<()> {
    let Some(pid) = r.policy_id else {
        return Ok(());
    };
    let layers = db::layers(&mut **tx, pid).await?;
    let repeat = db::policy(&mut **tx, pid)
        .await?
        .map_or(0, |p| p.repeat_count);
    let more = (r.layer as usize) + 1 < layers.len() || r.cycle < repeat;
    let due = layers
        .get(r.layer as usize)
        .filter(|_| more)
        .map(|l| now + l.delay_min * MINUTE);
    sqlx::query("UPDATE incidents SET next_escalation_at = ? WHERE number = ?")
        .bind(due)
        .bind(r.number)
        .execute(&mut **tx)
        .await?;
    if let Some(due) = due {
        let job = Job {
            kind: "escalate",
            due,
            incident: r.number,
            epoch: r.epoch,
            esc_step: step,
            ..Job::default()
        };
        add_job(tx, job).await?;
    }
    Ok(())
}

/// Where escalation goes after this layer: (layer, cycle), or None at the end.
pub(super) async fn next_layer(tx: &mut Tx<'_>, r: &Routing) -> Result<Option<(i64, i64)>> {
    let Some(pid) = r.policy_id else {
        return Ok(None);
    };
    let count = db::layers(&mut **tx, pid).await?.len() as i64;
    let repeat = db::policy(&mut **tx, pid)
        .await?
        .map_or(0, |p| p.repeat_count);
    Ok(if r.layer + 1 < count {
        Some((r.layer + 1, r.cycle))
    } else if r.cycle < repeat {
        Some((0, r.cycle + 1))
    } else {
        None
    })
}

/// Starts one person's rules for this incident from the beginning.
pub(super) async fn restart_rules(
    tx: &mut Tx<'_>,
    r: &Routing,
    person: i64,
    now: Millis,
) -> Result<()> {
    let round: i64 = sqlx::query_scalar(
        "UPDATE incident_assignees SET round = round + 1 WHERE incident = ? AND person_id = ?
         RETURNING round",
    )
    .bind(r.number)
    .bind(person)
    .fetch_one(&mut **tx)
    .await?;
    let urgency = Urgency::parse(&r.urgency).unwrap_or(Urgency::Urgent);
    for rule in db::rules(&mut **tx, person, Some(urgency)).await? {
        let job = Job {
            kind: "rule",
            due: now + rule.delay_min * MINUTE,
            incident: r.number,
            epoch: r.epoch,
            person: Some(person),
            rule: Some(rule.id),
            round,
            ..Job::default()
        };
        add_job(tx, job).await?;
    }
    Ok(())
}
