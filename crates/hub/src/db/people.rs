//! People and sign-in sessions (only a hash of each cookie is stored).

use super::{hash_token, random_token};
use crate::time::Millis;
use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub oidc_subject: Option<String>,
    pub email: Option<String>,
    pub is_admin: bool,
    pub created_at: Millis,
}

impl Person {
    /// "DY" for Dylan, "SM" for Sam Mendez.
    pub fn initials(&self) -> String {
        let words: Vec<&str> = self.name.split_whitespace().collect();
        let s: String = match words.as_slice() {
            [one] => one.chars().take(2).collect(),
            [first, .., last] => first.chars().take(1).chain(last.chars().take(1)).collect(),
            [] => "?".into(),
        };
        s.to_uppercase()
    }
}

const COLS: &str = "id, name, oidc_subject, email, is_admin, created_at";

/// Finds the person this OIDC subject signed in as, creating them on the
/// first sign-in (V23) with the default notification rules. Name, email
/// and admin follow the provider each time.
pub async fn sign_in_person(
    pool: &SqlitePool,
    subject: &str,
    name: &str,
    email: Option<&str>,
    is_admin: bool,
    now: Millis,
) -> Result<Person> {
    let known: bool = sqlx::query_scalar("SELECT COUNT(*) > 0 FROM people WHERE oidc_subject = ?")
        .bind(subject)
        .fetch_one(pool)
        .await?;
    sqlx::query(
        "INSERT INTO people (name, oidc_subject, email, is_admin, created_at) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(oidc_subject) DO UPDATE SET name = excluded.name, email = excluded.email,
           is_admin = excluded.is_admin",
    )
    .bind(name)
    .bind(subject)
    .bind(email)
    .bind(is_admin)
    .bind(now)
    .execute(pool)
    .await?;
    let person: Person =
        sqlx::query_as(&format!("SELECT {COLS} FROM people WHERE oidc_subject = ?"))
            .bind(subject)
            .fetch_one(pool)
            .await?;
    if !known {
        for r in super::default_rules() {
            super::create_rule(pool, person.id, &r, now).await?;
        }
    }
    Ok(person)
}

pub async fn create_session(
    pool: &SqlitePool,
    person: i64,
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

pub async fn session_person(pool: &SqlitePool, token: &str, now: Millis) -> Result<Option<Person>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM people WHERE id = (SELECT person_id FROM sessions WHERE token_hash = ? AND expires_at > ?)"
    ))
    .bind(hash_token(token))
    .bind(now)
    .fetch_optional(pool)
    .await?)
}

pub async fn delete_session(pool: &SqlitePool, token: &str) -> Result<()> {
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?")
        .bind(hash_token(token))
        .execute(pool)
        .await?;
    Ok(())
}
