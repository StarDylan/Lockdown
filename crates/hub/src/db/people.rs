//! The `people` table, and presence states.

use super::*;

#[derive(Debug, Clone, Default, FromRow, Serialize)]
pub struct PersonRow {
    pub id: String,
    pub name: String,
    /// The HA person this was imported from (identity only).
    pub ha_person_entity: Option<String>,
    pub ha_notify_service: Option<String>,
    /// Any entity whose state says home or away, and the states meaning home.
    pub ha_home_entity: Option<String>,
    pub home_states: String,
    /// Any entity whose state says awake, and the states meaning awake.
    pub ha_awake_entity: Option<String>,
    pub awake_states: String,
    /// Any entity whose state says "in a meeting", and the states meaning busy.
    pub ha_calendar_entity: Option<String>,
    pub meeting_states: String,
    pub roles: String,
}

impl PersonRow {
    pub fn role_list(&self) -> Vec<String> {
        split_list(&self.roles)
    }
    pub fn is_admin(&self) -> bool {
        self.role_list().iter().any(|r| r == "admin")
    }
}

pub fn split_list(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(str::to_string)
        .collect()
}

/// Reads an HA state against the states that mean "yes". Unknown and
/// unavailable states give `None` (unknown).
pub fn state_matches(yes_states: &str, state: &str) -> Option<bool> {
    match state {
        "unknown" | "unavailable" | "" => None,
        s => Some(
            split_list(yes_states)
                .iter()
                .any(|y| y.eq_ignore_ascii_case(s)),
        ),
    }
}

const PERSON_COLS: &str = "id, name, ha_person_entity, ha_notify_service, ha_home_entity,
    home_states, ha_awake_entity, awake_states, ha_calendar_entity, meeting_states, roles";

pub async fn people(pool: &SqlitePool) -> Result<Vec<PersonRow>> {
    Ok(
        sqlx::query_as(&format!("SELECT {PERSON_COLS} FROM people ORDER BY name"))
            .fetch_all(pool)
            .await?,
    )
}

pub async fn person(pool: &SqlitePool, id: &str) -> Result<Option<PersonRow>> {
    Ok(
        sqlx::query_as(&format!("SELECT {PERSON_COLS} FROM people WHERE id = ?"))
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn upsert_person(pool: &SqlitePool, p: &PersonRow, now: Millis) -> Result<()> {
    sqlx::query(
        "INSERT INTO people (id, name, ha_person_entity, ha_notify_service, ha_home_entity,
                             home_states, ha_awake_entity, awake_states, ha_calendar_entity,
                             meeting_states, roles, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name, ha_person_entity = excluded.ha_person_entity,
            ha_notify_service = excluded.ha_notify_service,
            ha_home_entity = excluded.ha_home_entity, home_states = excluded.home_states,
            ha_awake_entity = excluded.ha_awake_entity, awake_states = excluded.awake_states,
            ha_calendar_entity = excluded.ha_calendar_entity,
            meeting_states = excluded.meeting_states, roles = excluded.roles",
    )
    .bind(&p.id)
    .bind(&p.name)
    .bind(&p.ha_person_entity)
    .bind(&p.ha_notify_service)
    .bind(&p.ha_home_entity)
    .bind(&p.home_states)
    .bind(&p.ha_awake_entity)
    .bind(&p.awake_states)
    .bind(&p.ha_calendar_entity)
    .bind(&p.meeting_states)
    .bind(&p.roles)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_person(pool: &SqlitePool, id: &str) -> Result<()> {
    sqlx::query("DELETE FROM people WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn person_by_subject(pool: &SqlitePool, sub: &str) -> Result<Option<PersonRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {PERSON_COLS} FROM people WHERE oidc_subject = ?"
    ))
    .bind(sub)
    .fetch_optional(pool)
    .await?)
}

/// People nobody has signed in as yet.
pub async fn unlinked_people(pool: &SqlitePool) -> Result<Vec<PersonRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {PERSON_COLS} FROM people WHERE oidc_subject IS NULL ORDER BY name"
    ))
    .fetch_all(pool)
    .await?)
}

pub async fn link_subject(pool: &SqlitePool, person: &str, sub: Option<&str>) -> Result<()> {
    sqlx::query("UPDATE people SET oidc_subject = ? WHERE id = ?")
        .bind(sub)
        .bind(person)
        .execute(pool)
        .await?;
    if sub.is_none() {
        sqlx::query("DELETE FROM sessions WHERE person_id = ?")
            .bind(person)
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn is_linked(pool: &SqlitePool, person: &str) -> Result<bool> {
    let n: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM people WHERE id = ? AND oidc_subject IS NOT NULL")
            .bind(person)
            .fetch_one(pool)
            .await?;
    Ok(n > 0)
}
