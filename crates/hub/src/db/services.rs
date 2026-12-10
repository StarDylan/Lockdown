//! Services and their integrations. Integration keys are stored hashed (V20).

use super::{hash_token, random_token};
use crate::model::{SeverityMap, Urgency};
use crate::time::Millis;
use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Service {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub default_urgency: String,
    pub group_window_min: i64,
    pub created_at: Millis,
    pub policy_id: Option<i64>,
    pub policy_name: Option<String>,
    pub trigger_delay_min: i64,
    pub ack_timeout_min: i64,
    pub auto_resolve_min: i64,
    pub severity_map: String,
}

impl Service {
    pub fn urgency(&self) -> Urgency {
        Urgency::parse(&self.default_urgency).unwrap_or(Urgency::High)
    }
    pub fn mapping(&self) -> SeverityMap {
        SeverityMap::from_db(&self.severity_map)
    }
    pub fn fields(&self) -> ServiceFields {
        ServiceFields {
            name: self.name.clone(),
            description: self.description.clone(),
            default_urgency: self.urgency(),
            group_window_min: self.group_window_min,
            policy_id: self.policy_id,
            trigger_delay_min: self.trigger_delay_min,
            ack_timeout_min: self.ack_timeout_min,
            auto_resolve_min: self.auto_resolve_min,
            mapping: self.mapping(),
        }
    }
}

/// What a person sets on the service form.
#[derive(Debug, Clone)]
pub struct ServiceFields {
    pub name: String,
    pub description: String,
    pub default_urgency: Urgency,
    pub group_window_min: i64,
    pub policy_id: Option<i64>,
    pub trigger_delay_min: i64,
    pub ack_timeout_min: i64,
    pub auto_resolve_min: i64,
    pub mapping: SeverityMap,
}

impl ServiceFields {
    /// A service with just a name and the defaults.
    pub fn named(name: &str) -> ServiceFields {
        ServiceFields {
            name: name.into(),
            description: String::new(),
            default_urgency: Urgency::High,
            group_window_min: 0,
            policy_id: None,
            trigger_delay_min: 0,
            ack_timeout_min: 0,
            auto_resolve_min: 0,
            mapping: SeverityMap::default(),
        }
    }
}

const SERVICE_COLS: &str = "s.id, s.name, s.description, s.default_urgency, s.group_window_min,
    s.created_at, s.policy_id, p.name AS policy_name, s.trigger_delay_min, s.ack_timeout_min,
    s.auto_resolve_min, s.severity_map";
const SERVICE_FROM: &str = "services s LEFT JOIN escalation_policies p ON p.id = s.policy_id";

pub async fn services(pool: &SqlitePool) -> Result<Vec<Service>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {SERVICE_COLS} FROM {SERVICE_FROM} ORDER BY s.name"
    ))
    .fetch_all(pool)
    .await?)
}

pub async fn service(pool: &SqlitePool, id: i64) -> Result<Option<Service>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {SERVICE_COLS} FROM {SERVICE_FROM} WHERE s.id = ?"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub async fn service_by_name(pool: &SqlitePool, name: &str) -> Result<Option<Service>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {SERVICE_COLS} FROM {SERVICE_FROM} WHERE s.name = ?"
    ))
    .bind(name.trim())
    .fetch_optional(pool)
    .await?)
}

pub async fn create_service(pool: &SqlitePool, f: &ServiceFields, now: Millis) -> Result<i64> {
    Ok(sqlx::query(
        "INSERT INTO services (name, description, default_urgency, group_window_min, policy_id,
           trigger_delay_min, ack_timeout_min, auto_resolve_min, severity_map, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&f.name)
    .bind(&f.description)
    .bind(f.default_urgency.as_str())
    .bind(f.group_window_min)
    .bind(f.policy_id)
    .bind(f.trigger_delay_min)
    .bind(f.ack_timeout_min)
    .bind(f.auto_resolve_min)
    .bind(f.mapping.to_db())
    .bind(now)
    .execute(pool)
    .await?
    .last_insert_rowid())
}

pub async fn update_service(pool: &SqlitePool, id: i64, f: &ServiceFields) -> Result<()> {
    sqlx::query(
        "UPDATE services SET name = ?, description = ?, default_urgency = ?, group_window_min = ?,
           policy_id = ?, trigger_delay_min = ?, ack_timeout_min = ?, auto_resolve_min = ?,
           severity_map = ?
         WHERE id = ?",
    )
    .bind(&f.name)
    .bind(&f.description)
    .bind(f.default_urgency.as_str())
    .bind(f.group_window_min)
    .bind(f.policy_id)
    .bind(f.trigger_delay_min)
    .bind(f.ack_timeout_min)
    .bind(f.auto_resolve_min)
    .bind(f.mapping.to_db())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Integration {
    pub id: i64,
    pub service_id: i64,
    pub name: String,
    pub kind: String,
    pub key_hint: String,
    pub created_at: Millis,
    pub last_event_at: Option<Millis>,
}

pub const KINDS: [(&str, &str); 4] = [
    ("api", "Lockdown API"),
    ("grafana", "Grafana"),
    ("events_v2", "Events v2 compatible"),
    ("home_assistant", "Home Assistant"),
];

impl Integration {
    pub fn kind_label(&self) -> &'static str {
        KINDS
            .iter()
            .find(|(k, _)| *k == self.kind)
            .map(|(_, l)| *l)
            .unwrap_or("Lockdown API")
    }
}

const INT_COLS: &str = "id, service_id, name, kind, key_hint, created_at, last_event_at";

/// "ld_" and 32 hex characters.
fn new_key() -> (String, String) {
    let key = format!("ld_{}", &random_token()[..32]);
    let hint = format!("{}…{}", &key[..7], &key[key.len() - 3..]);
    (key, hint)
}

/// Creates an integration and returns it with its key, which is never shown again.
pub async fn create_integration(
    pool: &SqlitePool,
    service: i64,
    name: &str,
    kind: &str,
    now: Millis,
) -> Result<(i64, String)> {
    let (key, hint) = new_key();
    let id = sqlx::query(
        "INSERT INTO integrations (service_id, name, kind, key_hash, key_hint, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(service)
    .bind(name)
    .bind(kind)
    .bind(hash_token(&key))
    .bind(hint)
    .bind(now)
    .execute(pool)
    .await?
    .last_insert_rowid();
    Ok((id, key))
}

/// Gives an integration a new key; the old one stops working at once.
pub async fn rotate_integration(pool: &SqlitePool, id: i64) -> Result<String> {
    let (key, hint) = new_key();
    sqlx::query("UPDATE integrations SET key_hash = ?, key_hint = ? WHERE id = ?")
        .bind(hash_token(&key))
        .bind(hint)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(key)
}

pub async fn delete_integration(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM integrations WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn integration(pool: &SqlitePool, id: i64) -> Result<Option<Integration>> {
    Ok(
        sqlx::query_as(&format!("SELECT {INT_COLS} FROM integrations WHERE id = ?"))
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn integration_by_key(pool: &SqlitePool, key: &str) -> Result<Option<Integration>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {INT_COLS} FROM integrations WHERE key_hash = ?"
    ))
    .bind(hash_token(key.trim()))
    .fetch_optional(pool)
    .await?)
}

/// All integrations, or one service's.
pub async fn integrations(pool: &SqlitePool, service: Option<i64>) -> Result<Vec<Integration>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {INT_COLS} FROM integrations WHERE ?1 IS NULL OR service_id = ?1 ORDER BY service_id, name"
    ))
    .bind(service)
    .fetch_all(pool)
    .await?)
}

pub async fn touch_integration<'e>(
    db: impl sqlx::SqliteExecutor<'e>,
    id: i64,
    now: Millis,
) -> Result<()> {
    sqlx::query("UPDATE integrations SET last_event_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}
