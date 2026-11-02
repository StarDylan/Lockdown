//! CODE RED on the hub page (D31): while a Level 5 alarm is active, every
//! page gets a red top bar and frame, and a takeover banner until the
//! signed-in person has acknowledged it.

use crate::db;
use crate::engine::Engine;
use anyhow::Result;
use lockdown_protocol::Level;

#[derive(Clone)]
pub struct CodeRed {
    pub id: i64,
    pub title: String,
    pub drill: bool,
    /// The signed-in person has acknowledged it: the banner goes slim.
    pub acked: bool,
}

/// Active Level 5 alarms (not held by `depends`), for this person.
pub async fn load(engine: &Engine, me: &str) -> Result<Vec<CodeRed>> {
    let mut out = vec![];
    for a in db::active_alarms(&engine.db).await? {
        if a.level() < Level::Emergency || a.held {
            continue;
        }
        let acked = db::acks(&engine.db, a.id)
            .await?
            .iter()
            .any(|(p, _)| p == me);
        out.push(CodeRed {
            id: a.id,
            title: a.title.clone(),
            drill: a.is_drill,
            acked,
        });
    }
    // The ones still waiting for this person first.
    out.sort_by_key(|r| r.acked);
    Ok(out)
}
