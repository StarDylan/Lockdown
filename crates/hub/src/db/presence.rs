//! Where each person's presence comes from: a Home Assistant entity per
//! signal, and the states that count as "yes" (notifications.md, "Presence").

use crate::model::Signal;
use anyhow::Result;
use sqlx::{FromRow, SqliteExecutor, SqlitePool};

/// Where one of a person's presence signals comes from.
#[derive(Debug, Clone, FromRow, PartialEq)]
pub struct PresenceSource {
    pub person_id: i64,
    pub signal: String,
    pub entity_id: String,
    pub yes_states: String,
}

impl PresenceSource {
    pub fn is_yes(&self, state: &str) -> bool {
        self.yes_states
            .split(',')
            .any(|s| s.trim().eq_ignore_ascii_case(state.trim()))
    }
}

/// One person's sources, or everyone's.
pub async fn presence_sources<'e>(
    db: impl SqliteExecutor<'e>,
    person: Option<i64>,
) -> Result<Vec<PresenceSource>> {
    Ok(sqlx::query_as(
        "SELECT person_id, signal, entity_id, yes_states FROM presence_sources
         WHERE ?1 IS NULL OR person_id = ?1 ORDER BY person_id, signal",
    )
    .bind(person)
    .fetch_all(db)
    .await?)
}

pub async fn presence_source<'e>(
    db: impl SqliteExecutor<'e>,
    person: i64,
    signal: Signal,
) -> Result<Option<PresenceSource>> {
    Ok(sqlx::query_as(
        "SELECT person_id, signal, entity_id, yes_states FROM presence_sources
         WHERE person_id = ? AND signal = ?",
    )
    .bind(person)
    .bind(signal.as_str())
    .fetch_optional(db)
    .await?)
}

/// Sets a signal's entity and "yes" states; an empty entity clears it.
pub async fn set_presence_source(
    pool: &SqlitePool,
    person: i64,
    signal: Signal,
    entity: &str,
    yes: &str,
) -> Result<()> {
    if entity.trim().is_empty() {
        sqlx::query("DELETE FROM presence_sources WHERE person_id = ? AND signal = ?")
            .bind(person)
            .bind(signal.as_str())
            .execute(pool)
            .await?;
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO presence_sources (person_id, signal, entity_id, yes_states) VALUES (?, ?, ?, ?)
         ON CONFLICT (person_id, signal) DO UPDATE SET entity_id = excluded.entity_id,
         yes_states = excluded.yes_states",
    )
    .bind(person)
    .bind(signal.as_str())
    .bind(entity.trim())
    .bind(yes.trim())
    .execute(pool)
    .await?;
    Ok(())
}

/// The states that usually mean "yes" for an entity's domain.
pub fn default_yes(entity: &str) -> &'static str {
    match entity.split('.').next().unwrap_or("") {
        "person" | "device_tracker" => "home",
        "input_select" | "sensor" => "",
        _ => "on",
    }
}
