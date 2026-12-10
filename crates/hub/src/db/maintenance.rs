//! Maintenance windows and the alerts they suppressed (notifications.md, V21).

use crate::time::Millis;
use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, SqliteExecutor, SqlitePool};

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Window {
    pub id: i64,
    pub description: String,
    pub start_at: Millis,
    pub end_at: Millis,
    pub created_by_name: Option<String>,
    pub created_at: Millis,
    /// Service names, comma-separated.
    pub service_names: String,
    pub suppressed: i64,
}

impl Window {
    pub fn is_active(&self, now: Millis) -> bool {
        self.start_at <= now && now < self.end_at
    }
    pub fn is_planned(&self, now: Millis) -> bool {
        now < self.start_at
    }
}

const SELECT: &str = "SELECT w.id, w.description, w.start_at, w.end_at, p.name AS created_by_name,
    w.created_at,
    COALESCE((SELECT group_concat(s.name, ', ') FROM maintenance_services ms
       JOIN services s ON s.id = ms.service_id WHERE ms.window_id = w.id), '') AS service_names,
    (SELECT COUNT(*) FROM suppressed_alerts x WHERE x.window_id = w.id) AS suppressed
  FROM maintenance_windows w LEFT JOIN people p ON p.id = w.created_by";

/// Current and planned windows first (soonest end first), then the last 20 past ones.
pub async fn windows(pool: &SqlitePool, now: Millis) -> Result<(Vec<Window>, Vec<Window>)> {
    let open = sqlx::query_as(&format!(
        "{SELECT} WHERE w.end_at > ? ORDER BY w.start_at, w.id"
    ))
    .bind(now)
    .fetch_all(pool)
    .await?;
    let past = sqlx::query_as(&format!(
        "{SELECT} WHERE w.end_at <= ? ORDER BY w.end_at DESC LIMIT 20"
    ))
    .bind(now)
    .fetch_all(pool)
    .await?;
    Ok((open, past))
}

/// The service's windows that haven't ended.
pub async fn service_windows(pool: &SqlitePool, service: i64, now: Millis) -> Result<Vec<Window>> {
    Ok(sqlx::query_as(&format!(
        "{SELECT} WHERE w.end_at > ? AND EXISTS (SELECT 1 FROM maintenance_services ms
           WHERE ms.window_id = w.id AND ms.service_id = ?) ORDER BY w.start_at"
    ))
    .bind(now)
    .bind(service)
    .fetch_all(pool)
    .await?)
}

/// The window covering this service right now, if any.
pub async fn active_window<'e>(
    db: impl SqliteExecutor<'e>,
    service: i64,
    now: Millis,
) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT w.id FROM maintenance_windows w JOIN maintenance_services ms ON ms.window_id = w.id
         WHERE ms.service_id = ? AND w.start_at <= ? AND w.end_at > ? ORDER BY w.end_at DESC LIMIT 1",
    )
    .bind(service)
    .bind(now)
    .bind(now)
    .fetch_optional(db)
    .await?)
}

pub async fn create_window(
    pool: &SqlitePool,
    description: &str,
    start: Millis,
    end: Millis,
    services: &[i64],
    by: Option<i64>,
    now: Millis,
) -> Result<i64> {
    let mut tx = pool.begin().await?;
    let id = sqlx::query(
        "INSERT INTO maintenance_windows (description, start_at, end_at, created_by, created_at)
         VALUES (?, ?, ?, ?, ?)",
    )
    .bind(description)
    .bind(start)
    .bind(end)
    .bind(by)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    for s in services {
        sqlx::query(
            "INSERT OR IGNORE INTO maintenance_services (window_id, service_id) VALUES (?, ?)",
        )
        .bind(id)
        .bind(s)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(id)
}

/// Ends a current window now, or deletes a planned one.
pub async fn end_window(pool: &SqlitePool, id: i64, now: Millis) -> Result<()> {
    sqlx::query("DELETE FROM maintenance_windows WHERE id = ? AND start_at > ?")
        .bind(id)
        .bind(now)
        .execute(pool)
        .await?;
    sqlx::query("UPDATE maintenance_windows SET end_at = ? WHERE id = ? AND end_at > ?")
        .bind(now)
        .bind(id)
        .bind(now)
        .execute(pool)
        .await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Suppressed {
    pub id: i64,
    pub service_id: i64,
    pub integration_name: Option<String>,
    pub dedup_key: String,
    pub title: String,
    pub source: String,
    pub severity: Option<String>,
    pub at: Millis,
}

pub async fn suppressed_alerts(
    pool: &SqlitePool,
    service: i64,
    limit: i64,
) -> Result<Vec<Suppressed>> {
    Ok(sqlx::query_as(
        "SELECT x.id, x.service_id, g.name AS integration_name, x.dedup_key, x.title, x.source,
           x.severity, x.at
         FROM suppressed_alerts x LEFT JOIN integrations g ON g.id = x.integration_id
         WHERE x.service_id = ? ORDER BY x.at DESC, x.id DESC LIMIT ?",
    )
    .bind(service)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}
