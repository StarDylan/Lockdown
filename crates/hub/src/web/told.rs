//! Who an alarm has actually told, from its delivery log, so the page can
//! say when a person (or everyone) was reached but never heard about it.

use crate::db::{self, AlarmRow};
use anyhow::Result;
use sqlx::SqlitePool;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Told {
    /// Someone's phone or computer got it.
    pub any_sent: bool,
    pub any_failed: bool,
    /// People every delivery to whom failed: person id → why.
    untold: BTreeMap<String, String>,
}

impl Told {
    /// Why this person hasn't been told, if every attempt failed.
    pub fn why_not(&self, person: &str) -> Option<String> {
        self.untold.get(person).cloned()
    }
}

pub async fn told(pool: &SqlitePool, a: &AlarmRow) -> Result<Told> {
    let mut t = Told::default();
    let mut sent = vec![];
    for d in db::deliveries(pool, a.id).await? {
        if d.outcome == "sent" {
            t.any_sent = true;
            sent.push(d.person_id);
            continue;
        }
        t.any_failed = true;
        let why = t.untold.entry(d.person_id).or_default();
        let e = d.error.unwrap_or_else(|| "failed".into());
        if !why.split("; ").any(|w| w == e) {
            if !why.is_empty() {
                why.push_str("; ");
            }
            why.push_str(&e);
        }
    }
    t.untold.retain(|p, _| !sent.contains(p));
    Ok(t)
}

/// The warning for the alarm's page and the short flag for its row, for
/// the people who were reached, haven't acknowledged and weren't told.
pub fn warning(t: &Told, untold_names: &[String]) -> (String, String) {
    if untold_names.is_empty() {
        return (String::new(), String::new());
    }
    if !t.any_sent {
        return (
            "Nobody has been told about this alarm: every notification failed. \
             Lockdown tries everyone's phone and computers every minute for the first half hour."
                .into(),
            "Nobody told".into(),
        );
    }
    let names = match untold_names {
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
        [] => unreachable!(),
    };
    (
        format!("{names} couldn't be told about this alarm."),
        format!("{names} not told"),
    )
}
