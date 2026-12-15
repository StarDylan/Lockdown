//! What the hourly health check reads (install.md, "Health check", V60):
//! integrations that have gone quiet and notifications that failed.

use super::Integration;
use crate::time::{Millis, HOUR};
use anyhow::Result;
use sqlx::{FromRow, SqlitePool};

impl Integration {
    /// How long it has been quiet, if it's expected to send something
    /// every so often and hasn't: since its last event, or since it was
    /// made if it never sent one.
    pub fn overdue(&self, now: Millis) -> Option<Millis> {
        let since = self.last_event_at.unwrap_or(self.created_at);
        let quiet = now - since;
        (self.expect_every_hours > 0 && quiet > self.expect_every_hours * HOUR).then_some(quiet)
    }
}

/// An integration's health check settings, from its page.
pub async fn set_integration_watch(
    pool: &SqlitePool,
    id: i64,
    expect_every_hours: i64,
    heartbeat_only: bool,
) -> Result<()> {
    sqlx::query("UPDATE integrations SET expect_every_hours = ?, heartbeat_only = ? WHERE id = ?")
        .bind(expect_every_hours)
        .bind(heartbeat_only)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// A notification that failed, for the health check.
#[derive(Debug, Clone, FromRow)]
pub struct Failed {
    pub incident: i64,
    pub person: String,
    pub label: String,
    pub reason: Option<String>,
}

/// Notifications that failed since this time, newest first. Skipped ones
/// and ones that couldn't go out because something wasn't connected don't
/// count.
pub async fn failed_since(pool: &SqlitePool, since: Millis) -> Result<Vec<Failed>> {
    Ok(sqlx::query_as(
        "SELECT d.incident, p.name AS person, d.label, d.reason FROM deliveries d
         JOIN people p ON p.id = d.person_id
         WHERE d.result = 'failed' AND d.at > ? ORDER BY d.at DESC, d.id DESC",
    )
    .bind(since)
    .fetch_all(pool)
    .await?)
}
