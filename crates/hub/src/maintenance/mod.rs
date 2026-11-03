//! Nightly upkeep (P42): a backup copy of the database and retention
//! pruning, once a day after 3 AM local time.

use crate::db;
use crate::time::{date_time, local, Clock, Millis, MINUTE};
use anyhow::{Context, Result};
use chrono::{NaiveDateTime, Timelike};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

#[cfg(test)]
mod tests;

/// Backups go in `<LOCKDOWN_DATA>/backups`.
pub const BACKUP_DIR: &str = "backups";
/// How many nightly copies are kept.
pub const KEEP_BACKUPS: usize = 14;
/// Upkeep runs on the first check after this hour, local time.
pub const AFTER_HOUR: u32 = 3;
const DAY: Millis = 24 * 60 * MINUTE;
/// Resolved alarms, with their timeline, acks and deliveries.
pub const KEEP_ALARMS: Millis = 730 * DAY;
pub const KEEP_PRESENCE_LOG: Millis = 90 * DAY;
pub const KEEP_AUDIT: Millis = 730 * DAY;
const SETTING: &str = "maintenance";

/// What the last run did, shown on the Settings page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LastRun {
    pub at: Millis,
    pub backup: Option<String>,
    pub kept: usize,
    pub pruned: Pruned,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pruned {
    pub alarms: u64,
    pub presence_log: u64,
    pub audit_log: u64,
    pub sessions: u64,
}

/// Whether today's run is still to do: the local date moved on since the
/// last run and it's past `AFTER_HOUR`. The first run happens at once.
pub fn due(last: Option<NaiveDateTime>, now: NaiveDateTime) -> bool {
    match last {
        None => true,
        Some(last) => now.date() > last.date() && now.hour() >= AFTER_HOUR,
    }
}

/// Checks every 15 minutes and runs when due.
pub async fn run(pool: SqlitePool, clock: Arc<dyn Clock>, data_dir: PathBuf) {
    loop {
        let last = last_run(&pool).await.map(|r| r.at);
        let now = clock.now();
        if due(
            last.map(|t| local(t).naive_local()),
            local(now).naive_local(),
        ) {
            let r = nightly(&pool, &data_dir.join(BACKUP_DIR), now).await;
            match &r.error {
                Some(e) => tracing::error!("nightly upkeep: {e}"),
                None => tracing::info!("nightly upkeep: {r:?}"),
            }
            if let Err(e) = save(&pool, &r).await {
                tracing::error!("saving upkeep result: {e:#}");
            }
        }
        tokio::time::sleep(Duration::from_secs(15 * 60)).await;
    }
}

/// Backs up, then prunes. A failed backup doesn't stop the pruning of
/// things that are past keeping anyway, but it's reported.
pub async fn nightly(pool: &SqlitePool, dir: &Path, now: Millis) -> LastRun {
    let mut r = LastRun {
        at: now,
        ..Default::default()
    };
    match backup(pool, dir, now).await {
        Ok((path, kept)) => {
            r.backup = path.file_name().map(|n| n.to_string_lossy().into_owned());
            r.kept = kept;
        }
        Err(e) => r.error = Some(format!("backup failed: {e:#}")),
    }
    match prune(pool, now).await {
        Ok(p) => r.pruned = p,
        Err(e) => {
            let e = format!("pruning failed: {e:#}");
            r.error = Some(r.error.map_or(e.clone(), |b| format!("{b}; {e}")));
        }
    }
    r
}

/// `VACUUM INTO <dir>/lockdown-YYYY-MM-DD.db` (a consistent copy taken
/// while the hub runs), then removes all but the newest `KEEP_BACKUPS`.
pub async fn backup(pool: &SqlitePool, dir: &Path, now: Millis) -> Result<(PathBuf, usize)> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(format!("lockdown-{}.db", local(now).format("%Y-%m-%d")));
    // VACUUM INTO won't overwrite: a second run on one day replaces it.
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    sqlx::query("VACUUM INTO ?")
        .bind(path.to_string_lossy().as_ref())
        .execute(pool)
        .await
        .with_context(|| format!("writing {}", path.display()))?;
    let mut copies: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("lockdown-") && n.ends_with(".db"))
        })
        .collect();
    // The date in the name sorts oldest first.
    copies.sort();
    let extra = copies.len().saturating_sub(KEEP_BACKUPS);
    for old in copies.drain(..extra) {
        std::fs::remove_file(&old).with_context(|| format!("removing {}", old.display()))?;
    }
    Ok((path, copies.len()))
}

/// Deletes what's past keeping. Alarms whose source still fires stay
/// (P23 needs them), and their acks, timeline and deliveries go with them.
pub async fn prune(pool: &SqlitePool, now: Millis) -> Result<Pruned> {
    let alarms = sqlx::query(
        "DELETE FROM alarms WHERE state = 'resolved' AND source_firing = 0 AND resolved_at < ?",
    )
    .bind(now - KEEP_ALARMS)
    .execute(pool)
    .await?
    .rows_affected();
    let presence_log = sqlx::query("DELETE FROM presence_log WHERE at < ?")
        .bind(now - KEEP_PRESENCE_LOG)
        .execute(pool)
        .await?
        .rows_affected();
    let audit_log = sqlx::query("DELETE FROM audit_log WHERE at < ?")
        .bind(now - KEEP_AUDIT)
        .execute(pool)
        .await?
        .rows_affected();
    let sessions = sqlx::query("DELETE FROM sessions WHERE expires_at < ?")
        .bind(now)
        .execute(pool)
        .await?
        .rows_affected();
    Ok(Pruned {
        alarms,
        presence_log,
        audit_log,
        sessions,
    })
}

pub async fn last_run(pool: &SqlitePool) -> Option<LastRun> {
    let v = db::get_setting(pool, SETTING).await.ok()??;
    serde_json::from_str(&v).ok()
}

async fn save(pool: &SqlitePool, r: &LastRun) -> Result<()> {
    db::set_setting(pool, SETTING, &serde_json::to_string(r)?).await
}

/// One line for the Settings page.
pub fn describe(r: Option<&LastRun>) -> (String, bool) {
    let Some(r) = r else {
        return ("Not run yet.".into(), true);
    };
    let when = date_time(r.at);
    if let Some(e) = &r.error {
        return (format!("Failed {when}: {e}"), false);
    }
    let p = r.pruned;
    let removed = p.alarms + p.presence_log + p.audit_log + p.sessions;
    (
        format!(
            "Last backup {when} · {} kept in {BACKUP_DIR}/ · {removed} old rows removed",
            r.kept
        ),
        true,
    )
}
