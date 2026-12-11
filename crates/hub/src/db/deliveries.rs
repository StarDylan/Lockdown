//! The notifications sent to people, and what became of each
//! (notifications.md).

use crate::time::Millis;
use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

/// One notification and what became of it.
#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Delivery {
    pub id: i64,
    pub incident: i64,
    pub person_id: i64,
    pub person_name: String,
    pub contact_method_id: Option<i64>,
    pub label: String,
    pub at: Millis,
    pub result: String,
    pub reason: Option<String>,
}

const DELIVERY_SELECT: &str = "SELECT d.id, d.incident, d.person_id, p.name AS person_name,
    d.contact_method_id, d.label, d.at, d.result, d.reason
  FROM deliveries d JOIN people p ON p.id = d.person_id";

pub async fn incident_deliveries(pool: &SqlitePool, incident: i64) -> Result<Vec<Delivery>> {
    Ok(sqlx::query_as(&format!(
        "{DELIVERY_SELECT} WHERE d.incident = ? ORDER BY d.at, d.id"
    ))
    .bind(incident)
    .fetch_all(pool)
    .await?)
}

pub async fn person_deliveries(
    pool: &SqlitePool,
    person: i64,
    limit: i64,
) -> Result<Vec<Delivery>> {
    Ok(sqlx::query_as(&format!(
        "{DELIVERY_SELECT} WHERE d.person_id = ? ORDER BY d.at DESC, d.id DESC LIMIT ?"
    ))
    .bind(person)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}
