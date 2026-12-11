//! Presence conditions on notification rules and policy layers, and holding
//! either until a person's presence is known (notifications.md, V58).
//!
//! A layer with conditions doesn't assign its people straight away: each is
//! put in `held`, and the timer pass checks them a moment later, the way a
//! rule due now runs from `jobs`. A hold whose answer is still unknown, and
//! set to wait, stays there and is checked again every second.

use super::deliver::Pending;
use super::escalate::routing;
use super::{Engine, Tx};
use crate::model::{Condition, IfUnknown};
use crate::time::{Millis, MINUTE};
use anyhow::Result;
use sqlx::FromRow;

/// What a person's presence says about a list of conditions.
pub(super) enum Verdict {
    /// Go ahead. Any signals listed were unknown and went ahead anyway.
    Go(Vec<&'static str>),
    /// This condition is false.
    No(Condition),
    /// These signals are unknown, and the rule or layer waits for them.
    Wait(Vec<&'static str>),
}

/// "Whether Sam is home or awake is unknown".
pub(super) fn unknown(name: &str, signals: &[&str]) -> String {
    format!("Whether {name} is {} is unknown", signals.join(" or "))
}

/// " Held 4 minutes until Sam's presence was known."
pub(super) fn waited(name: &str, since: Millis, now: Millis) -> String {
    match (now - since) / MINUTE {
        0 => format!(" Held until {name}'s presence was known."),
        1 => format!(" Held 1 minute until {name}'s presence was known."),
        m => format!(" Held {m} minutes until {name}'s presence was known."),
    }
}

#[derive(Debug, FromRow)]
pub(super) struct Hold {
    pub id: i64,
    pub incident: i64,
    pub person_id: i64,
    pub kind: String,
    pub layer: i64,
    pub rule_id: Option<i64>,
    pub epoch: i64,
    pub round: i64,
    pub since: Millis,
    pub waiting: bool,
}

/// What became of a hold when it was checked.
pub(super) enum Released {
    /// Still unknown: keep it.
    Kept,
    /// Done with, and maybe something to send.
    Done(Vec<Pending>),
}

impl Engine {
    pub(super) async fn judge(&self, person: i64, cs: &[Condition], ifu: IfUnknown) -> Verdict {
        let mut unknown = vec![];
        for c in cs {
            match self.presence.signal(person, c.signal).await {
                Some(v) if v != c.want => return Verdict::No(*c),
                Some(_) => {}
                None => unknown.push(c.signal.phrase(true)),
            }
        }
        match ifu {
            IfUnknown::Wait if !unknown.is_empty() => Verdict::Wait(unknown),
            _ => Verdict::Go(unknown),
        }
    }

    /// Checks every hold once. Returns how many were done with.
    pub(super) async fn run_holds(&self) -> Result<usize> {
        let any: Option<i64> = sqlx::query_scalar("SELECT id FROM held LIMIT 1")
            .fetch_optional(&self.db)
            .await?;
        if any.is_none() {
            return Ok(0);
        }
        let w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let holds: Vec<Hold> = sqlx::query_as(
            "SELECT id, incident, person_id, kind, layer, rule_id, epoch, round, since, waiting
             FROM held ORDER BY id",
        )
        .fetch_all(&mut *tx)
        .await?;
        let (mut done, mut pending, mut touched) = (0, vec![], vec![]);
        for h in holds {
            let released = match routing(&mut tx, h.incident).await? {
                None => Released::Done(vec![]),
                Some(r) if r.status != "triggered" => Released::Done(vec![]),
                Some(r) if h.kind == "layer" => self.release_layer(&mut tx, &r, &h, now).await?,
                Some(r) => self.release_rule(&mut tx, &r, &h, now).await?,
            };
            if let Released::Done(p) = released {
                sqlx::query("DELETE FROM held WHERE id = ?")
                    .bind(h.id)
                    .execute(&mut *tx)
                    .await?;
                pending.extend(p);
                done += 1;
                touched.push(h.incident);
            } else if !h.waiting {
                touched.push(h.incident);
            }
        }
        tx.commit().await?;
        drop(w);
        self.announce(touched);
        self.send_all(pending).await?;
        Ok(done)
    }
}

/// "home and awake".
pub(super) fn phrases(cs: &[Condition]) -> String {
    let ps: Vec<&str> = cs.iter().map(|c| c.phrase()).collect();
    ps.join(" and ")
}

/// Holds a person on a layer, or a rule, until checked. Returns false if
/// the same thing was already held.
#[allow(clippy::too_many_arguments)]
pub(super) async fn hold(
    tx: &mut Tx<'_>,
    kind: &str,
    incident: i64,
    person: i64,
    layer: i64,
    rule: Option<i64>,
    epoch: i64,
    round: i64,
    waiting: bool,
    now: Millis,
) -> Result<bool> {
    Ok(sqlx::query(
        "INSERT OR IGNORE INTO held (incident, person_id, kind, layer, rule_id, epoch, round, since, waiting)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(incident)
    .bind(person)
    .bind(kind)
    .bind(layer)
    .bind(rule)
    .bind(epoch)
    .bind(round)
    .bind(now)
    .bind(waiting)
    .execute(&mut **tx)
    .await?
    .rows_affected()
        > 0)
}

/// Lets go of everything held for an incident: it was acknowledged,
/// resolved or reassigned.
pub(super) async fn drop_holds(tx: &mut Tx<'_>, incident: i64) -> Result<()> {
    sqlx::query("DELETE FROM held WHERE incident = ?")
        .bind(incident)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
