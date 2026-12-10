//! SQLite access (D34). Queries are checked at runtime, so the build needs
//! no database. Only the engine writes incidents and alerts.

use crate::time::Millis;
use anyhow::{Context, Result};
use rand::RngCore;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use std::path::Path;
use std::str::FromStr;

mod api_tokens;
mod assign;
mod devices;
mod ha;
mod incidents;
mod maintenance;
mod notify;
mod people;
mod policies;
mod presence;
mod services;

pub use api_tokens::*;
pub use assign::*;
pub use devices::*;
pub use ha::*;
pub use incidents::*;
pub use maintenance::*;
pub use notify::*;
pub use people::*;
pub use policies::*;
pub use presence::*;
pub use services::*;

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
    sqlx::migrate!("./migrations").run(&pool).await?;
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
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// 24 random bytes as hex.
pub fn random_token() -> String {
    let mut b = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

/// SHA-256 as hex. Session cookies and integration keys are stored this way (V20).
pub fn hash_token(token: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub async fn audit(
    pool: &SqlitePool,
    at: Millis,
    person: Option<i64>,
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
