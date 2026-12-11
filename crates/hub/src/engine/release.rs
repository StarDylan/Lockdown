//! Checking a hold again (hold.rs): assigning a held person on their layer,
//! or running a held rule, once their presence is known.

use super::deliver::record;
use super::escalate::{restart_rules, Routing};
use super::hold::{phrases, unknown, waited, Hold, Released, Verdict};
use super::{log, Engine, Tx};
use crate::db;
use crate::time::Millis;
use anyhow::Result;

impl Engine {
    /// Assigns a held person if their layer's conditions are met now.
    pub(super) async fn release_layer(
        &self,
        tx: &mut Tx<'_>,
        r: &Routing,
        h: &Hold,
        now: Millis,
    ) -> Result<Released> {
        let Some(pid) = r.policy_id else {
            return Ok(Released::Done(vec![]));
        };
        let (Some(policy), Some(p)) = (
            db::policy(&mut **tx, pid).await?,
            db::person(&mut **tx, h.person_id).await?,
        ) else {
            return Ok(Released::Done(vec![]));
        };
        let layers = db::layers(&mut **tx, pid).await?;
        let Some(l) = layers.get(h.layer as usize).filter(|l| l.has(p.id)) else {
            return Ok(Released::Done(vec![]));
        };
        let at = format!("layer {} of {}", h.layer + 1, policy.name);
        let n = r.number;
        let after = if h.waiting {
            waited(&p.name, h.since, now)
        } else {
            String::new()
        };
        match self.judge(p.id, &l.conditions, l.if_unknown).await {
            Verdict::No(c) => {
                let text = format!("Didn't assign {} on {at}", p.name);
                let why = format!("{} isn't {}.{after}", p.name, c.phrase());
                log(tx, n, now, "assign_skipped", None, &text, Some(&why)).await?;
            }
            Verdict::Wait(u) => {
                if !h.waiting {
                    let text = format!("Waiting to assign {} on {at}", p.name);
                    let why = format!(
                        "{}. They'll be assigned once it's known, if the incident is still triggered.",
                        unknown(&p.name, &u)
                    );
                    log(tx, n, now, "held", None, &text, Some(&why)).await?;
                    sqlx::query("UPDATE held SET waiting = 1 WHERE id = ?")
                        .bind(h.id)
                        .execute(&mut **tx)
                        .await?;
                }
                return Ok(Released::Kept);
            }
            Verdict::Go(u) => {
                let new = sqlx::query(
                    "INSERT OR IGNORE INTO incident_assignees (incident, person_id, assigned_at)
                     VALUES (?, ?, ?)",
                )
                .bind(n)
                .bind(p.id)
                .bind(now)
                .execute(&mut **tx)
                .await?
                .rows_affected()
                    > 0;
                let text = if new {
                    format!("Assigned to {} by {at}", p.name)
                } else {
                    format!("Notifying {} again: {at}", p.name)
                };
                let mut why = match u.as_slice() {
                    [] => format!("{} is {}.", p.name, phrases(&l.conditions)),
                    u => format!("{}, so they were assigned anyway.", unknown(&p.name, u)),
                };
                why += &after;
                log(tx, n, now, "assigned", None, &text, Some(&why)).await?;
                restart_rules(tx, r, p.id, now).await?;
            }
        }
        Ok(Released::Done(vec![]))
    }

    /// Runs a held rule once, if its person's presence is known now and the
    /// assignee hasn't started over since.
    pub(super) async fn release_rule(
        &self,
        tx: &mut Tx<'_>,
        r: &Routing,
        h: &Hold,
        now: Millis,
    ) -> Result<Released> {
        let round: Option<i64> = sqlx::query_scalar(
            "SELECT round FROM incident_assignees WHERE incident = ? AND person_id = ?",
        )
        .bind(r.number)
        .bind(h.person_id)
        .fetch_optional(&mut **tx)
        .await?;
        let (Some(rule), Some(p), Some(i)) = (
            db::rule(&mut **tx, h.rule_id.unwrap_or(0)).await?,
            db::person(&mut **tx, h.person_id).await?,
            db::incident(&mut **tx, r.number).await?,
        ) else {
            return Ok(Released::Done(vec![]));
        };
        if h.epoch != r.epoch || round != Some(h.round) {
            return Ok(Released::Done(vec![]));
        }
        let after = waited(&p.name, h.since, now);
        Ok(Released::Done(
            match self
                .judge(p.id, &rule.conditions(), rule.if_unknown())
                .await
            {
                Verdict::Wait(_) => return Ok(Released::Kept),
                Verdict::No(c) => {
                    let why = format!("{} isn't {}.{after}", p.name, c.phrase());
                    let label = rule.method_label();
                    record(
                        tx, &i, &p.name, p.id, None, &rule, &label, "skipped", &why, now,
                    )
                    .await?;
                    vec![]
                }
                Verdict::Go(_) => self.rule_sends(tx, &i, &p, &rule, after, now).await?,
            },
        ))
    }
}
