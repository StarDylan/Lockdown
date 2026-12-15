//! Who is assigned to which incident, and lookups of people.

use super::Person;
use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, SqliteExecutor, SqlitePool};

const PERSON_COLS: &str = "id, name, oidc_subject, email, is_admin, created_at";

pub async fn people<'e>(db: impl SqliteExecutor<'e>) -> Result<Vec<Person>> {
    Ok(
        sqlx::query_as(&format!("SELECT {PERSON_COLS} FROM people ORDER BY name"))
            .fetch_all(db)
            .await?,
    )
}

pub async fn person<'e>(db: impl SqliteExecutor<'e>, id: i64) -> Result<Option<Person>> {
    Ok(
        sqlx::query_as(&format!("SELECT {PERSON_COLS} FROM people WHERE id = ?"))
            .bind(id)
            .fetch_optional(db)
            .await?,
    )
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Assignee {
    pub person_id: i64,
    pub name: String,
    pub assigned_at: i64,
}

impl Assignee {
    pub fn initials(&self) -> String {
        Person {
            id: self.person_id,
            name: self.name.clone(),
            oidc_subject: None,
            email: None,
            is_admin: false,
            created_at: 0,
        }
        .initials()
    }
}

pub async fn assignees<'e>(db: impl SqliteExecutor<'e>, incident: i64) -> Result<Vec<Assignee>> {
    Ok(sqlx::query_as(
        "SELECT a.person_id, p.name, a.assigned_at FROM incident_assignees a
         JOIN people p ON p.id = a.person_id WHERE a.incident = ? ORDER BY a.assigned_at, p.name",
    )
    .bind(incident)
    .fetch_all(db)
    .await?)
}

/// Assignees of many incidents at once, for the list: (incident, name).
pub async fn assignee_names(pool: &SqlitePool, incidents: &[i64]) -> Result<Vec<(i64, String)>> {
    if incidents.is_empty() {
        return Ok(vec![]);
    }
    let list = incidents
        .iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(",");
    // `list` is made of integers only.
    Ok(sqlx::query_as(&format!(
        "SELECT a.incident, p.name FROM incident_assignees a JOIN people p ON p.id = a.person_id
         WHERE a.incident IN ({list}) ORDER BY a.assigned_at, p.name"
    ))
    .fetch_all(pool)
    .await?)
}

/// Whether at least one of the person's rules for this urgency names a
/// contact method they have, so an incident would reach them somehow.
pub async fn reaches(
    pool: &SqlitePool,
    person: i64,
    urgency: crate::model::Urgency,
) -> Result<bool> {
    let methods = super::contact_methods(pool, person).await?;
    let rules = super::rules(pool, person, Some(urgency.into())).await?;
    Ok(rules
        .iter()
        .any(|r| r.contact_method_id.is_some() || methods.iter().any(|m| m.kind() == r.kind())))
}
