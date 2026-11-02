//! Sign-in sessions; only a hash of each cookie is stored.

use super::*;

pub fn hash_token(token: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub async fn create_session(
    pool: &SqlitePool,
    person: &str,
    now: Millis,
    expires: Millis,
) -> Result<String> {
    let token = random_token();
    sqlx::query(
        "INSERT INTO sessions (token_hash, person_id, created_at, expires_at) VALUES (?, ?, ?, ?)",
    )
    .bind(hash_token(&token))
    .bind(person)
    .bind(now)
    .bind(expires)
    .execute(pool)
    .await?;
    sqlx::query("DELETE FROM sessions WHERE expires_at < ?")
        .bind(now)
        .execute(pool)
        .await?;
    Ok(token)
}

pub async fn session_person(pool: &SqlitePool, token: &str, now: Millis) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar(
            "SELECT person_id FROM sessions WHERE token_hash = ? AND expires_at > ?",
        )
        .bind(hash_token(token))
        .bind(now)
        .fetch_optional(pool)
        .await?,
    )
}

pub async fn delete_session(pool: &SqlitePool, token: &str) -> Result<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
        .bind(hash_token(token))
        .execute(pool)
        .await?;
    Ok(())
}
