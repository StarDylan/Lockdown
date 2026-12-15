//! Telling people an incident has resolved, through their Resolved rules
//! (notifications.md, "When an incident resolves", V59).
//!
//! It goes to everyone who was assigned to the incident or sent a
//! notification about it, except whoever resolved it. Each rule runs once,
//! right away; its conditions are checked as usual, but an unknown signal
//! can't wait, since nothing is left to wait for.

use super::deliver::{record, Pending};
use super::hold::{unknown, Verdict};
use super::outside::NoticeEvent;
use super::Engine;
use crate::db;
use crate::model::{Level, Status};
use anyhow::Result;

impl Engine {
    /// Runs the Resolved rules for these incidents, if they're resolved.
    /// `by` is the person who resolved them, who isn't told.
    pub(super) async fn tell_resolved(&self, numbers: &[i64], by: Option<i64>) -> Result<()> {
        if numbers.is_empty() {
            return Ok(());
        }
        let w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let mut pending: Vec<Pending> = vec![];
        for &n in numbers {
            let Some(i) = db::incident(&mut *tx, n).await? else {
                continue;
            };
            // A merged incident lives on in the one it joined.
            if i.status() != Status::Resolved || i.merged_into.is_some() {
                continue;
            }
            let people: Vec<i64> = sqlx::query_scalar(
                "SELECT person_id FROM incident_assignees WHERE incident = ?1
                 UNION SELECT person_id FROM deliveries WHERE incident = ?1 AND result = 'sent'
                 ORDER BY 1",
            )
            .bind(n)
            .fetch_all(&mut *tx)
            .await?;
            for pid in people.into_iter().filter(|p| Some(*p) != by) {
                let Some(p) = db::person(&mut *tx, pid).await? else {
                    continue;
                };
                for rule in db::rules(&mut *tx, pid, Some(Level::Resolved)).await? {
                    let label = rule.method_label();
                    match self.judge(pid, &rule.conditions(), rule.if_unknown()).await {
                        Verdict::No(c) => {
                            let why = format!("{} isn't {}", p.name, c.phrase());
                            record(
                                &mut tx, &i, &p.name, pid, None, &rule, &label, "skipped", &why,
                                now,
                            )
                            .await?;
                        }
                        Verdict::Wait(u) => {
                            let why = format!(
                                "{}, and the incident has resolved, so there's nothing to wait for",
                                unknown(&p.name, &u)
                            );
                            record(
                                &mut tx, &i, &p.name, pid, None, &rule, &label, "skipped", &why,
                                now,
                            )
                            .await?;
                        }
                        Verdict::Go(u) => {
                            let remark = match u.as_slice() {
                                [] => String::new(),
                                u => format!(" {}, so it ran anyway.", unknown(&p.name, u)),
                            };
                            let sends = self.rule_sends(&mut tx, &i, &p, &rule, remark, now);
                            pending.extend(sends.await?.into_iter().map(|mut s| {
                                s.notice.event = NoticeEvent::ResolvedNotice;
                                s
                            }));
                        }
                    }
                }
            }
        }
        tx.commit().await?;
        drop(w);
        self.announce(numbers.iter().copied());
        self.send_all(pending).await
    }
}
