//! Running a person's notification rule: checking its conditions, picking
//! its contact methods, sending, and recording each delivery in the timeline
//! (notifications.md, "Notifications going out").

use super::escalate::{add_job, Job, Routing};
use super::hold::{hold, unknown, Verdict};
use super::outside::{Notice, NoticeEvent, Sent};
use super::{log, Engine, Tx};
use crate::db::{self, ContactMethod, Incident, Person, Rule};
use crate::model::MethodKind;
use crate::time::{Millis, MINUTE};
use anyhow::Result;

/// A notification decided on and not yet sent.
pub(super) struct Pending {
    person_id: i64,
    person: String,
    method: ContactMethod,
    rule: Rule,
    pub notice: Notice,
    /// " Whether Sam is home is unknown, so it ran anyway."
    remark: String,
}

/// "Mac · CODE RED takeover", "Script: Flash kitchen lights red".
pub fn method_label(m: &ContactMethod, style: &str) -> String {
    match m.kind() {
        MethodKind::Script => format!("Script: {}", m.name),
        MethodKind::Notify => m.name.clone(),
        k => format!("{} · {}", m.name, k.style_label(style)),
    }
}

impl Engine {
    pub(super) fn notice(
        &self,
        i: &Incident,
        event: NoticeEvent,
        person: &str,
        style: &str,
    ) -> Notice {
        Notice {
            event,
            incident: i.number,
            title: i.title.clone(),
            service: i.service_name.clone(),
            urgency: i.urgency(),
            created_at: i.created_at,
            url: self.incident_url(i.number),
            person: person.into(),
            style: style.into(),
        }
    }

    /// A rule is due: schedule its repeat, check its conditions and decide
    /// what to send. Skips are recorded here; sends come back as `Pending`.
    pub(super) async fn plan_rule(
        &self,
        tx: &mut Tx<'_>,
        r: &Routing,
        person: i64,
        rule_id: i64,
        round: i64,
        now: Millis,
    ) -> Result<Vec<Pending>> {
        let (Some(rule), Some(p), Some(i)) = (
            db::rule(&mut **tx, rule_id).await?,
            db::person(&mut **tx, person).await?,
            db::incident(&mut **tx, r.number).await?,
        ) else {
            return Ok(vec![]);
        };
        if rule.repeat_min > 0 {
            let job = Job {
                kind: "rule",
                due: now + rule.repeat_min.max(1) * MINUTE,
                incident: r.number,
                epoch: r.epoch,
                person: Some(person),
                rule: Some(rule_id),
                round,
                ..Job::default()
            };
            add_job(tx, job).await?;
        }
        match self
            .judge(person, &rule.conditions(), rule.if_unknown())
            .await
        {
            Verdict::No(c) => {
                let why = format!("{} isn't {}", p.name, c.phrase());
                let label = rule.method_label();
                record(
                    tx, &i, &p.name, person, None, &rule, &label, "skipped", &why, now,
                )
                .await?;
                Ok(vec![])
            }
            Verdict::Wait(u) => {
                let (n, epoch) = (r.number, r.epoch);
                if hold(
                    tx,
                    "rule",
                    n,
                    person,
                    0,
                    Some(rule_id),
                    epoch,
                    round,
                    true,
                    now,
                )
                .await?
                {
                    let text = format!("Waiting to notify {} by {}", p.name, rule.method_label());
                    let why = format!(
                        "{}. The rule runs once it's known, if the incident is still triggered. Rule: {}.",
                        unknown(&p.name, &u),
                        rule.summary()
                    );
                    log(tx, n, now, "held", None, &text, Some(&why)).await?;
                }
                Ok(vec![])
            }
            Verdict::Go(u) => {
                let remark = match u.as_slice() {
                    [] => String::new(),
                    u => format!(" {}, so it ran anyway.", unknown(&p.name, u)),
                };
                self.rule_sends(tx, &i, &p, &rule, remark, now).await
            }
        }
    }

    /// The rule's contact methods, each a notification to send; or a skip
    /// when the person has none of its kind.
    pub(super) async fn rule_sends(
        &self,
        tx: &mut Tx<'_>,
        i: &Incident,
        p: &Person,
        rule: &Rule,
        remark: String,
        now: Millis,
    ) -> Result<Vec<Pending>> {
        let person = p.id;
        let methods: Vec<ContactMethod> = match rule.contact_method_id {
            Some(id) => db::contact_method(&mut **tx, id)
                .await?
                .into_iter()
                .collect(),
            None => db::contact_methods(&mut **tx, person)
                .await?
                .into_iter()
                .filter(|m| m.kind() == rule.kind())
                .collect(),
        };
        if methods.is_empty() {
            let why = format!(
                "{} has no {} contact methods yet",
                p.name,
                rule.kind().label().to_lowercase()
            );
            let label = rule.method_label();
            record(
                tx, i, &p.name, person, None, rule, &label, "skipped", &why, now,
            )
            .await?;
            return Ok(vec![]);
        }
        Ok(methods
            .into_iter()
            .map(|method| Pending {
                person_id: person,
                person: p.name.clone(),
                notice: self.notice(i, NoticeEvent::Triggered, &p.name, &rule.style),
                method,
                rule: rule.clone(),
                remark: remark.clone(),
            })
            .collect())
    }

    /// Sends outside the write lock, then records each result.
    pub(super) async fn send_all(&self, pending: Vec<Pending>) -> Result<()> {
        for p in pending {
            let sent = self.notifier.send(&p.method, &p.notice).await;
            let _w = self.write.lock().await;
            let now = self.now();
            let mut tx = self.db.begin().await?;
            let Some(i) = db::incident(&mut *tx, p.notice.incident).await? else {
                continue;
            };
            let label = method_label(&p.method, &p.rule.style);
            let reason = match &sent {
                Sent::Delivered(s) => format!("{s}."),
                Sent::Failed(s) => format!("Failed: {s}."),
                Sent::NotConnected(s) => format!("Not sent: {s}."),
            } + &p.remark;
            let (pid, mid) = (p.person_id, Some(p.method.id));
            record(
                &mut tx,
                &i,
                &p.person,
                pid,
                mid,
                &p.rule,
                &label,
                sent.result(),
                &reason,
                now,
            )
            .await?;
            if matches!(sent, Sent::Delivered(_)) {
                sqlx::query("UPDATE contact_methods SET last_used_at = ? WHERE id = ?")
                    .bind(now)
                    .bind(p.method.id)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;
            self.announce([i.number]);
        }
        Ok(())
    }
}

/// A delivery row and its timeline line.
#[allow(clippy::too_many_arguments)]
pub(super) async fn record(
    tx: &mut Tx<'_>,
    i: &Incident,
    person: &str,
    person_id: i64,
    method: Option<i64>,
    rule: &Rule,
    label: &str,
    result: &str,
    reason: &str,
    now: Millis,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO deliveries (incident, person_id, contact_method_id, rule_id, label, at, result, reason)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(i.number)
    .bind(person_id)
    .bind(method)
    .bind(rule.id)
    .bind(label)
    .bind(now)
    .bind(result)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    // Skips and failures get their own kinds so the timeline can show them
    // apart from sends: either can mean someone wasn't told.
    let (kind, text) = match result {
        "sent" => ("notified", format!("Notified {person} by {label}")),
        "skipped" => (
            "notify_skipped",
            format!("Skipped notifying {person} by {label}"),
        ),
        _ => (
            "notify_failed",
            format!("Couldn't notify {person} by {label}"),
        ),
    };
    let reason = reason.trim_end_matches('.');
    let detail = format!("{reason}. Rule: {}.", rule.summary());
    log(tx, i.number, now, kind, None, &text, Some(&detail)).await
}
