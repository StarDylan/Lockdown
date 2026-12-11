//! Paired computers (D47). Pairing makes a device with its own token and a
//! Desktop contact method pointing at it; unpairing removes both.

use super::{hash_token, random_token};
use crate::model::MethodKind;
use crate::time::Millis;
use anyhow::Result;
use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, FromRow)]
pub struct Device {
    pub id: String,
    pub person_id: i64,
    pub person_name: String,
    pub name: String,
    pub os: Option<String>,
    pub version: Option<String>,
    pub has_stream_deck: bool,
    pub paired_at: Millis,
    pub last_seen_at: Option<Millis>,
}

impl Device {
    /// "Mac", "Windows PC" or "computer".
    pub fn os_name(&self) -> &'static str {
        os_name(self.os.as_deref().unwrap_or_default())
    }
}

pub fn os_name(os: &str) -> &'static str {
    match os {
        "macos" => "Mac",
        "windows" => "Windows PC",
        _ => "computer",
    }
}

const SELECT: &str = "SELECT d.id, d.person_id, p.name AS person_name, d.name, d.os, d.version,
    d.has_stream_deck, d.paired_at, d.last_seen_at
  FROM devices d JOIN people p ON p.id = d.person_id";

/// Pairs a computer: returns its ID and its token, which is shown only once.
pub async fn pair_device(
    pool: &SqlitePool,
    person: i64,
    name: &str,
    os: Option<&str>,
    now: Millis,
) -> Result<(String, String)> {
    let id = format!("dev_{}", &random_token()[..12]);
    let token = format!("ldag_{}", random_token());
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO devices (id, person_id, name, os, token_hash, paired_at) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(person)
    .bind(name)
    .bind(os)
    .bind(hash_token(&token))
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO contact_methods (person_id, kind, name, address, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(person)
    .bind(MethodKind::Desktop.as_str())
    .bind(name)
    .bind(&id)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok((id, token))
}

pub async fn device_by_token(pool: &SqlitePool, token: &str) -> Result<Option<Device>> {
    Ok(sqlx::query_as(&format!("{SELECT} WHERE d.token_hash = ?"))
        .bind(hash_token(token))
        .fetch_optional(pool)
        .await?)
}

#[cfg(test)]
pub async fn device(pool: &SqlitePool, id: &str) -> Result<Option<Device>> {
    Ok(sqlx::query_as(&format!("{SELECT} WHERE d.id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

/// Everyone's computers, or one person's.
pub async fn devices(pool: &SqlitePool, person: Option<i64>) -> Result<Vec<Device>> {
    Ok(sqlx::query_as(&format!(
        "{SELECT} WHERE ?1 IS NULL OR d.person_id = ?1 ORDER BY p.name, d.name"
    ))
    .bind(person)
    .fetch_all(pool)
    .await?)
}

/// Unpairs a computer: its token stops working and its contact method
/// (and the rules that named it) go.
pub async fn delete_device(pool: &SqlitePool, id: &str) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM contact_methods WHERE kind = 'desktop' AND address = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM devices WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn device_hello(
    pool: &SqlitePool,
    id: &str,
    version: &str,
    os: &str,
    has_stream_deck: bool,
    now: Millis,
) -> Result<()> {
    sqlx::query(
        "UPDATE devices SET version = ?, os = ?, has_stream_deck = ?, last_seen_at = ? WHERE id = ?",
    )
    .bind(version)
    .bind(os)
    .bind(has_stream_deck)
    .bind(now)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn device_seen(pool: &SqlitePool, id: &str, now: Millis) -> Result<()> {
    sqlx::query("UPDATE devices SET last_seen_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}
