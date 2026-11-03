//! SQLite access (D34). Queries are checked at runtime so the build needs
//! no database.

use crate::defaults::{builtin_chains, BUILTIN_RAISES};
use crate::routing::{Chain, IfNobody, Target};
use crate::time::Millis;
use anyhow::{Context, Result};
use rand::RngCore;
use serde::Serialize;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use sqlx::FromRow;
use std::path::Path;
use std::str::FromStr;

pub async fn open(path: &Path) -> Result<SqlitePool> {
    let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    migrate(&pool).await?;
    Ok(pool)
}

/// A private in-memory database, for tests.
#[cfg(test)]
pub async fn memory() -> Result<SqlitePool> {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await?;
    migrate(&pool).await?;
    Ok(pool)
}

async fn migrate(pool: &SqlitePool) -> Result<()> {
    sqlx::migrate!("./migrations").run(pool).await?;
    Ok(())
}

pub fn random_token() -> String {
    let mut b = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

pub async fn get_setting(pool: &SqlitePool, key: &str) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
            .bind(key)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn set_setting(pool: &SqlitePool, key: &str, value: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

/// Reads a secret setting, creating it on first use.
pub async fn secret(pool: &SqlitePool, key: &str) -> Result<String> {
    if let Some(v) = get_setting(pool, key).await? {
        return Ok(v);
    }
    let v = random_token();
    set_setting(pool, key, &v).await?;
    Ok(v)
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct AuditRow {
    pub at: Millis,
    pub person_id: Option<String>,
    pub entity: String,
    pub entity_id: Option<String>,
    pub change_json: String,
}

pub async fn audit_log(pool: &SqlitePool, limit: i64) -> Result<Vec<AuditRow>> {
    Ok(sqlx::query_as(
        "SELECT at, person_id, entity, entity_id, change_json FROM audit_log ORDER BY at DESC, id DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

pub async fn audit(
    pool: &SqlitePool,
    at: Millis,
    person: Option<&str>,
    entity: &str,
    entity_id: &str,
    change: &serde_json::Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO audit_log (at, person_id, entity, entity_id, change_json) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(at)
    .bind(person)
    .bind(entity)
    .bind(entity_id)
    .bind(change.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

mod alarms;
mod chains;
mod devices;
mod people;
mod sessions;

pub use alarms::*;
pub use chains::*;
pub use devices::*;
pub use people::*;
pub use sessions::*;
