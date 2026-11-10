//! Personal API tokens (D60). Only a hash of each token is stored, like
//! sign-in sessions; the token itself is shown once when it's made.

use super::*;

/// Every token starts with this, so it's easy to spot in a script or a leak.
pub const API_TOKEN_PREFIX: &str = "ldk_";

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ApiTokenRow {
    pub id: i64,
    pub person_id: String,
    pub name: String,
    pub created_at: Millis,
    pub last_used_at: Option<Millis>,
}

/// Makes a token for `person` and returns it with its row id.
pub async fn create_api_token(
    pool: &SqlitePool,
    person: &str,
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

/// The person a token acts as (and the token's name), noting when it was used.
pub async fn api_token_person(
    pool: &SqlitePool,
    token: &str,
    now: Millis,
) -> Result<Option<(String, String)>> {
    let hash = hash_token(token);
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT person_id, name FROM api_tokens WHERE token_hash = ?")
            .bind(&hash)
            .fetch_optional(pool)
            .await?;
    if row.is_some() {
        sqlx::query("UPDATE api_tokens SET last_used_at = ? WHERE token_hash = ?")
            .bind(now)
            .bind(&hash)
            .execute(pool)
            .await?;
    }
    Ok(row)
}

/// Everyone's tokens (`None`) or one person's, newest first.
pub async fn api_tokens(pool: &SqlitePool, person: Option<&str>) -> Result<Vec<ApiTokenRow>> {
    Ok(sqlx::query_as(
        "SELECT id, person_id, name, created_at, last_used_at FROM api_tokens
         WHERE ?1 IS NULL OR person_id = ?1 ORDER BY created_at DESC, id DESC",
    )
    .bind(person)
    .fetch_all(pool)
    .await?)
}

pub async fn api_token(pool: &SqlitePool, id: i64) -> Result<Option<ApiTokenRow>> {
    Ok(sqlx::query_as(
        "SELECT id, person_id, name, created_at, last_used_at FROM api_tokens WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub async fn delete_api_token(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM api_tokens WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Recent alarms, active or not, newest first (the API's `?resolved=true`).
pub async fn recent_alarms(pool: &SqlitePool, limit: i64) -> Result<Vec<AlarmRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {ALARM_COLS} FROM alarms ORDER BY fired_at DESC, id DESC LIMIT ?"
    ))
    .bind(limit)
    .fetch_all(pool)
    .await?)
}
