//! Nightly backups (install.md § Backups): once a day after 3 AM local
//! time, a consistent copy of the database goes to `/data/backups`, the
//! newest 14 are kept, and expired sign-ins are removed. The last run is
//! kept in `upkeep` for the Integrations page and `/metrics`.

use crate::time::{date_time, local, Clock, Millis};
use anyhow::{Context, Result};
use chrono::{NaiveDateTime, Timelike};
use sqlx::{FromRow, SqlitePool};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

#[cfg(test)]
mod tests;

/// Backups go in `<LOCKDOWN_DATA>/backups`.
pub const BACKUP_DIR: &str = "backups";
/// How many nightly copies are kept.
pub const KEEP: usize = 14;
/// It runs on the first check after this hour, local time.
pub const AFTER_HOUR: u32 = 3;

/// How the last run went.
#[derive(Debug, Clone, FromRow, PartialEq)]
pub struct LastRun {
    pub ran_at: Millis,
    /// The copy's file name, when it worked.
    pub file: Option<String>,
    pub error: Option<String>,
}

impl LastRun {
    /// One line for a person: "Last backup Dec 10, 3:04 AM (lockdown-2026-12-10.db)".
    pub fn describe(&self) -> String {
        let when = date_time(self.ran_at);
        match (&self.error, &self.file) {
            (Some(e), _) => format!("The backup at {when} failed: {e}"),
            (None, Some(f)) => format!("Last backup {when} ({f} in /data/{BACKUP_DIR})"),
            (None, None) => format!("Last backup {when}"),
        }
    }
}

/// Whether today's run is still to do: the local date moved on since the
/// last run and it's past `AFTER_HOUR`. A new hub runs at once.
pub fn due(last: Option<NaiveDateTime>, now: NaiveDateTime) -> bool {
    match last {
        None => true,
        Some(last) => now.date() > last.date() && now.hour() >= AFTER_HOUR,
    }
}

/// Checks every 15 minutes and runs when due.
pub async fn run(pool: SqlitePool, clock: Arc<dyn Clock>, data_dir: PathBuf) {
    loop {
        let last = last_run(&pool).await.ok().flatten().map(|r| r.ran_at);
        let now = clock.now();
        if due(
            last.map(|t| local(t).naive_local()),
            local(now).naive_local(),
        ) {
            let r = nightly(&pool, &data_dir.join(BACKUP_DIR), now).await;
            match &r.error {
                Some(e) => tracing::error!("nightly backup: {e}"),
                None => tracing::info!("nightly backup: {}", r.describe()),
            }
            if let Err(e) = save(&pool, &r).await {
                tracing::error!("saving the backup result: {e:#}");
            }
        }
        tokio::time::sleep(Duration::from_secs(15 * 60)).await;
    }
}

/// Backs up, then removes expired sign-ins.
pub async fn nightly(pool: &SqlitePool, dir: &Path, now: Millis) -> LastRun {
    let mut r = LastRun {
        ran_at: now,
        file: None,
        error: None,
    };
    match backup(pool, dir, now).await {
        Ok(path) => r.file = path.file_name().map(|n| n.to_string_lossy().into_owned()),
        Err(e) => r.error = Some(format!("{e:#}")),
    }
    let expired = sqlx::query("DELETE FROM sessions WHERE expires_at < ?")
        .bind(now)
        .execute(pool)
        .await;
    if let Err(e) = expired {
        tracing::warn!("removing expired sign-ins: {e}");
    }
    r
}

/// `VACUUM INTO <dir>/lockdown-YYYY-MM-DD.db` (a consistent copy taken
/// while the hub runs), then removes all but the newest `KEEP`.
pub async fn backup(pool: &SqlitePool, dir: &Path, now: Millis) -> Result<PathBuf> {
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
    let extra = copies.len().saturating_sub(KEEP);
    for old in copies.drain(..extra) {
        std::fs::remove_file(&old).with_context(|| format!("removing {}", old.display()))?;
    }
    Ok(path)
}

pub async fn last_run(pool: &SqlitePool) -> Result<Option<LastRun>> {
    Ok(
        sqlx::query_as("SELECT ran_at, file, error FROM upkeep WHERE id = 1")
            .fetch_optional(pool)
            .await?,
    )
}

/// When the last backup that worked was written, for `/metrics`.
pub async fn last_success(pool: &SqlitePool) -> Result<Option<Millis>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'last_backup_ok'")
            .fetch_optional(pool)
            .await?
            .and_then(|v: String| v.parse().ok()),
    )
}

pub async fn save(pool: &SqlitePool, r: &LastRun) -> Result<()> {
    sqlx::query(
        "INSERT INTO upkeep (id, ran_at, file, error) VALUES (1, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET ran_at = excluded.ran_at, file = excluded.file,
           error = excluded.error",
    )
    .bind(r.ran_at)
    .bind(&r.file)
    .bind(&r.error)
    .execute(pool)
    .await?;
    if r.error.is_none() {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('last_backup_ok', ?)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(r.ran_at.to_string())
        .execute(pool)
        .await?;
    }
    Ok(())
}
