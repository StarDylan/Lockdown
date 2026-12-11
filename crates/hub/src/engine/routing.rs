//! Reassign, Escalate, Snooze and Merge, for one incident or many
//! (model.md, notifications.md).

use super::close::raise;
use super::escalate::{add_job, next_layer, reach, restart_rules, routing, Job};
use super::hold::drop_holds;
use super::outside::NoticeEvent;
use super::status::set_status;
use super::{log, note, Actor, Engine, Tx};
use crate::db;
use crate::model::{Status, Urgency};
use crate::time::{clock_time, date_time, Millis, DAY, MINUTE};
use anyhow::{bail, Result};

/// Who Reassign hands incidents to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignTo {
    Person(i64),
    /// A policy, from its layer 1.
    Policy(i64),
}

impl Engine {
    /// Replaces the assignees. A reassigned incident is triggered again, as in PagerDuty.
    pub async fn reassign(
        &self,
        numbers: &[i64],
        by: &Actor,
        to: AssignTo,
        text: &str,
    ) -> Result<usize> {
        let name = match to {
            AssignTo::Person(id) => db::person(&self.db, id).await?.map(|p| p.name),
            AssignTo::Policy(id) => db::policy(&self.db, id).await?.map(|p| p.name),
        };
        let Some(name) = name else {
            bail!("that person or policy doesn't exist");
        };
        let _w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let ns = eligible(&mut tx, numbers, |s| s != Status::Resolved).await?;
        for &n in &ns {
            reassign_one(&mut tx, n, to, &name, by, now).await?;
            notes(&mut tx, n, now, by, text).await?;
        }
        tx.commit().await?;
        drop(_w);
        self.done(&ns);
        Ok(ns.len())
    }

    /// Reaches the next layer now. An acknowledged incident is triggered again.
    pub async fn escalate(&self, numbers: &[i64], by: &Actor, text: &str) -> Result<usize> {
        let _w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let mut changed = vec![];
        for n in eligible(&mut tx, numbers, |s| s != Status::Resolved).await? {
            let Some(r) = routing(&mut tx, n).await? else {
                continue;
            };
            let Some((layer, cycle)) = next_layer(&mut tx, &r).await? else {
                continue;
            };
            sqlx::query(
                "UPDATE incidents SET status = 'triggered', acknowledged_at = NULL,
                   acknowledged_by = NULL, epoch = epoch + 1, snoozed_until = NULL
                 WHERE number = ?",
            )
            .bind(n)
            .execute(&mut *tx)
            .await?;
            let line = format!("Escalated to layer {} by {}", layer + 1, by.name());
            log(&mut tx, n, now, "escalated", by.person_id(), &line, None).await?;
            let r = routing(&mut tx, n).await?.unwrap_or(r);
            reach(&mut tx, &r, layer, cycle, now).await?;
            notes(&mut tx, n, now, by, text).await?;
            changed.push(n);
        }
        if changed.is_empty() {
            bail!("there's no further layer to escalate to");
        }
        tx.commit().await?;
        drop(_w);
        self.done(&changed);
        Ok(changed.len())
    }

    /// Snoozes acknowledged incidents: they go back to triggered after `minutes`.
    pub async fn snooze(
        &self,
        numbers: &[i64],
        by: &Actor,
        minutes: i64,
        text: &str,
    ) -> Result<usize> {
        if !(1..=7 * 24 * 60).contains(&minutes) {
            bail!("a snooze lasts from 1 minute to 7 days");
        }
        let _w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let ns = eligible(&mut tx, numbers, |s| s == Status::Acknowledged).await?;
        let until = now + minutes * MINUTE;
        for &n in &ns {
            let epoch: i64 = sqlx::query_scalar(
                "UPDATE incidents SET snoozed_until = ?, epoch = epoch + 1 WHERE number = ?
                 RETURNING epoch",
            )
            .bind(until)
            .bind(n)
            .fetch_one(&mut *tx)
            .await?;
            let job = Job {
                kind: "snooze_end",
                due: until,
                incident: n,
                epoch,
                ..Job::default()
            };
            add_job(&mut tx, job).await?;
            let when = if minutes * MINUTE < DAY {
                clock_time(until)
            } else {
                date_time(until)
            };
            let line = format!("Snoozed by {} until {when}", by.name());
            log(&mut tx, n, now, "snoozed", by.person_id(), &line, None).await?;
            notes(&mut tx, n, now, by, text).await?;
        }
        tx.commit().await?;
        drop(_w);
        self.done(&ns);
        Ok(ns.len())
    }

    /// Moves the alerts of every other listed incident into the first one and
    /// resolves the rest as merged.
    pub async fn merge(&self, numbers: &[i64], by: &Actor, text: &str) -> Result<usize> {
        let Some((&into, rest)) = numbers.split_first() else {
            bail!("pick the incidents to merge");
        };
        let _w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let target = db::incident(&mut *tx, into).await?;
        if !target.as_ref().is_some_and(|i| i.is_open()) {
            bail!("#{into} isn't open, so nothing can be merged into it");
        }
        let mut merged = vec![];
        for &n in rest.iter().filter(|&&n| n != into) {
            let Some(i) = db::incident(&mut *tx, n).await?.filter(|i| i.is_open()) else {
                continue;
            };
            sqlx::query("UPDATE alerts SET incident = ? WHERE incident = ?")
                .bind(into)
                .bind(n)
                .execute(&mut *tx)
                .await?;
            set_status(&mut tx, n, Status::Resolved, by, now).await?;
            sqlx::query("UPDATE incidents SET merged_into = ? WHERE number = ?")
                .bind(into)
                .bind(n)
                .execute(&mut *tx)
                .await?;
            let who = by.name();
            log(
                &mut tx,
                n,
                now,
                "merged",
                by.person_id(),
                &format!("Merged into #{into} by {who}"),
                None,
            )
            .await?;
            let text = format!("Merged #{n} into this incident by {who}: {}", i.title);
            log(&mut tx, into, now, "merged", by.person_id(), &text, None).await?;
            let u = Urgency::parse(&i.urgency).unwrap_or(Urgency::Low);
            raise(&mut tx, into, u, now).await?;
            merged.push(n);
        }
        if !text.trim().is_empty() && !merged.is_empty() {
            note(&mut tx, into, now, by, text.trim()).await?;
        }
        tx.commit().await?;
        drop(_w);
        self.announce(merged.iter().copied().chain([into]));
        let closed: Vec<_> = merged.iter().map(|&n| (n, NoticeEvent::Resolved)).collect();
        self.follow_up(&closed).await?;
        Ok(merged.len())
    }

    fn done(&self, changed: &[i64]) {
        self.announce(changed.iter().copied());
        self.kick();
    }
}

/// The listed incidents (once each) whose status `allowed` accepts.
async fn eligible(
    tx: &mut Tx<'_>,
    numbers: &[i64],
    allowed: impl Fn(Status) -> bool,
) -> Result<Vec<i64>> {
    let mut out = vec![];
    for &n in numbers {
        if out.contains(&n) {
            continue;
        }
        if super::status_of(tx, n).await?.is_some_and(&allowed) {
            out.push(n);
        }
    }
    Ok(out)
}

async fn notes(tx: &mut Tx<'_>, n: i64, now: Millis, by: &Actor, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return Ok(());
    }
    note(tx, n, now, by, text.trim()).await
}

async fn reassign_one(
    tx: &mut Tx<'_>,
    n: i64,
    to: AssignTo,
    name: &str,
    by: &Actor,
    now: Millis,
) -> Result<()> {
    let policy = match to {
        AssignTo::Policy(id) => Some(id),
        AssignTo::Person(_) => None,
    };
    sqlx::query(
        "UPDATE incidents SET status = 'triggered', acknowledged_at = NULL, acknowledged_by = NULL,
           epoch = epoch + 1, snoozed_until = NULL, next_escalation_at = NULL, started = 1,
           layer = 0, cycle = 0, policy_id = ?
         WHERE number = ?",
    )
    .bind(policy)
    .bind(n)
    .execute(&mut **tx)
    .await?;
    sqlx::query("DELETE FROM incident_assignees WHERE incident = ?")
        .bind(n)
        .execute(&mut **tx)
        .await?;
    drop_holds(tx, n).await?;
    let line = format!("Reassigned to {name} by {}", by.name());
    log(tx, n, now, "assigned", by.person_id(), &line, None).await?;
    let Some(r) = routing(tx, n).await? else {
        return Ok(());
    };
    match to {
        AssignTo::Person(p) => {
            sqlx::query(
                "INSERT INTO incident_assignees (incident, person_id, assigned_at) VALUES (?, ?, ?)",
            )
            .bind(n)
            .bind(p)
            .bind(now)
            .execute(&mut **tx)
            .await?;
            restart_rules(tx, &r, p, now).await
        }
        AssignTo::Policy(_) => reach(tx, &r, 0, 0, now).await,
    }
}
