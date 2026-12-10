//! Personal API tokens for the scripts API (api.md § Scripts API). Only a
//! hash of each token is stored; the token is shown once when it's made.

use super::{hash_token, person, random_token, Person};
use crate::time::Millis;
use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

/// Every token starts with this, so it's easy to spot in a script or a leak.
pub const API_TOKEN_PREFIX: &str = "ldk_";

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ApiToken {
    pub id: i64,
    pub person_id: i64,
    pub name: String,
    pub created_at: Millis,
    pub last_used_at: Option<Millis>,
}

/// Makes a token for `person` and returns its row id and the token.
pub async fn create_api_token(
    pool: &SqlitePool,
    person: i64,
    name: &str,
    now: Millis,
) -> Result<(i64, String)> {
    let token = format!("{API_TOKEN_PREFIX}{}", random_token());
    let id = sqlx::query(
        "INSERT INTO api_tokens (person_id, name, token_hash, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(person)
    .bind(name)
    .bind(hash_token(&token))
    .bind(now)
    .execute(pool)
    .await?
    .last_insert_rowid();
    Ok((id, token))
}

/// The person a token acts as, noting when it was used.
pub async fn api_token_person(
    pool: &SqlitePool,
    token: &str,
    now: Millis,
) -> Result<Option<Person>> {
    let hash = hash_token(token.trim());
    let owner: Option<i64> =
        sqlx::query_scalar("SELECT person_id FROM api_tokens WHERE token_hash = ?")
            .bind(&hash)
            .fetch_optional(pool)
            .await?;
    let Some(owner) = owner else {
        return Ok(None);
    };
    sqlx::query("UPDATE api_tokens SET last_used_at = ? WHERE token_hash = ?")
        .bind(now)
        .bind(&hash)
        .execute(pool)
        .await?;
    person(pool, owner).await
}

/// One person's tokens, newest first.
pub async fn api_tokens(pool: &SqlitePool, person: i64) -> Result<Vec<ApiToken>> {
    Ok(sqlx::query_as(
        "SELECT id, person_id, name, created_at, last_used_at FROM api_tokens
         WHERE person_id = ? ORDER BY created_at DESC, id DESC",
    )
    .bind(person)
    .fetch_all(pool)
    .await?)
}

/// Deletes one of the person's tokens. Returns its name if it was theirs.
pub async fn delete_api_token(pool: &SqlitePool, person: i64, id: i64) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar("DELETE FROM api_tokens WHERE id = ? AND person_id = ? RETURNING name")
            .bind(id)
            .bind(person)
            .fetch_optional(pool)
            .await?,
    )
}
