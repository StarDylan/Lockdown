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
    /// It covers every service, including ones added later (V46).
    pub all_services: bool,
    /// Service names, comma-separated; empty when it covers everything.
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
    w.created_at, w.all_services,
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
        "{SELECT} WHERE w.end_at > ? AND (w.all_services OR EXISTS (SELECT 1 FROM maintenance_services ms
           WHERE ms.window_id = w.id AND ms.service_id = ?)) ORDER BY w.start_at"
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
        "SELECT w.id FROM maintenance_windows w
         WHERE (w.all_services OR EXISTS (SELECT 1 FROM maintenance_services ms
                 WHERE ms.window_id = w.id AND ms.service_id = ?))
           AND w.start_at <= ? AND w.end_at > ? ORDER BY w.end_at DESC LIMIT 1",
    )
    .bind(service)
    .bind(now)
    .bind(now)
    .fetch_optional(db)
    .await?)
}

/// What a window covers and when; the form's fields once checked.
#[derive(Debug, Clone, Default)]
pub struct WindowFields {
    pub description: String,
    pub start: Millis,
    pub end: Millis,
    /// Every service, including ones added later.
    pub everything: bool,
    /// The services, when not everything.
    pub services: Vec<i64>,
}

pub async fn window(pool: &SqlitePool, id: i64) -> Result<Option<Window>> {
    Ok(sqlx::query_as(&format!("{SELECT} WHERE w.id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

/// The services a window names (none when it covers everything).
pub async fn window_services(pool: &SqlitePool, id: i64) -> Result<Vec<i64>> {
    Ok(
        sqlx::query_scalar("SELECT service_id FROM maintenance_services WHERE window_id = ?")
            .bind(id)
            .fetch_all(pool)
            .await?,
    )
}

pub async fn create_window(
    pool: &SqlitePool,
    f: &WindowFields,
    by: Option<i64>,
    now: Millis,
) -> Result<i64> {
    let mut tx = pool.begin().await?;
    let id = sqlx::query(
        "INSERT INTO maintenance_windows (description, start_at, end_at, all_services, created_by, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&f.description)
    .bind(f.start)
    .bind(f.end)
    .bind(f.everything)
    .bind(by)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    set_services(&mut tx, id, f).await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn update_window(pool: &SqlitePool, id: i64, f: &WindowFields) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE maintenance_windows SET description = ?, start_at = ?, end_at = ?, all_services = ?
         WHERE id = ?",
    )
    .bind(&f.description)
    .bind(f.start)
    .bind(f.end)
    .bind(f.everything)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    set_services(&mut tx, id, f).await?;
    tx.commit().await?;
    Ok(())
}

async fn set_services(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: i64,
    f: &WindowFields,
) -> Result<()> {
    sqlx::query("DELETE FROM maintenance_services WHERE window_id = ?")
        .bind(id)
        .execute(&mut **tx)
        .await?;
    let services: &[i64] = if f.everything { &[] } else { &f.services };
    for s in services {
        sqlx::query(
            "INSERT OR IGNORE INTO maintenance_services (window_id, service_id) VALUES (?, ?)",
        )
        .bind(id)
        .bind(s)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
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

/// Deletes a window and the alerts it held back, as if it never existed (V55).
pub async fn delete_window(pool: &SqlitePool, id: i64) -> Result<()> {
    let mut tx = pool.begin().await?;
    for sql in [
        "DELETE FROM suppressed_alerts WHERE window_id = ?",
        "DELETE FROM maintenance_services WHERE window_id = ?",
        "DELETE FROM maintenance_windows WHERE id = ?",
    ] {
        sqlx::query(sql).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Suppressed {
    pub id: i64,
    pub service_id: i64,
    pub service_name: String,
    pub integration_name: Option<String>,
    pub dedup_key: String,
    pub title: String,
    pub source: String,
    pub severity: Option<String>,
    pub at: Millis,
}

/// What a window held back, newest first.
pub async fn suppressed_alerts(
    pool: &SqlitePool,
    window: i64,
    limit: i64,
) -> Result<Vec<Suppressed>> {
    Ok(sqlx::query_as(
        "SELECT x.id, x.service_id, s.name AS service_name, g.name AS integration_name, x.dedup_key,
           x.title, x.source, x.severity, x.at
         FROM suppressed_alerts x JOIN services s ON s.id = x.service_id
         LEFT JOIN integrations g ON g.id = x.integration_id
         WHERE x.window_id = ? ORDER BY x.at DESC, x.id DESC LIMIT ?",
    )
    .bind(window)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}
