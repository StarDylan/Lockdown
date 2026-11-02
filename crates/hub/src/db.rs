//! SQLite access (D34). Queries are checked at runtime so the build needs
//! no database.

use crate::defaults::{builtin_chains, BUILTIN_RAISES};
use crate::routing::{Chain, IfNobody, Target};
use crate::time::Millis;
use anyhow::{Context, Result};
use rand::RngCore;
use serde::Serialize;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use sqlx::FromRow;
use std::path::Path;
use std::str::FromStr;

pub async fn open(path: &Path) -> Result<SqlitePool> {
    let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", path.display()))?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await
        .with_context(|| format!("opening {}", path.display()))?;
    migrate(&pool).await?;
    Ok(pool)
}

/// A private in-memory database, for tests.
#[cfg(test)]
pub async fn memory() -> Result<SqlitePool> {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await?;
    migrate(&pool).await?;
    Ok(pool)
}

async fn migrate(pool: &SqlitePool) -> Result<()> {
    sqlx::migrate!("./migrations").run(pool).await?;
    Ok(())
}

pub fn random_token() -> String {
    let mut b = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut b);
    hex::encode(b)
}

pub async fn get_setting(pool: &SqlitePool, key: &str) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
            .bind(key)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn set_setting(pool: &SqlitePool, key: &str, value: &str) -> Result<()> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(pool)
    .await?;
    Ok(())
}

/// Reads a secret setting, creating it on first use.
pub async fn secret(pool: &SqlitePool, key: &str) -> Result<String> {
    if let Some(v) = get_setting(pool, key).await? {
        return Ok(v);
    }
    let v = random_token();
    set_setting(pool, key, &v).await?;
    Ok(v)
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct PersonRow {
    pub id: String,
    pub name: String,
    pub ha_person_entity: Option<String>,
    pub ha_notify_service: Option<String>,
    pub ha_awake_entity: Option<String>,
    pub ha_calendar_entity: Option<String>,
    pub roles: String,
}

impl PersonRow {
    pub fn role_list(&self) -> Vec<String> {
        self.roles
            .split(',')
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(str::to_string)
            .collect()
    }
}

const PERSON_COLS: &str =
    "id, name, ha_person_entity, ha_notify_service, ha_awake_entity, ha_calendar_entity, roles";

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
        "INSERT INTO people (id, name, ha_person_entity, ha_notify_service, ha_awake_entity,
                             ha_calendar_entity, roles, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name, ha_person_entity = excluded.ha_person_entity,
            ha_notify_service = excluded.ha_notify_service,
            ha_awake_entity = excluded.ha_awake_entity,
            ha_calendar_entity = excluded.ha_calendar_entity, roles = excluded.roles",
    )
    .bind(&p.id)
    .bind(&p.name)
    .bind(&p.ha_person_entity)
    .bind(&p.ha_notify_service)
    .bind(&p.ha_awake_entity)
    .bind(&p.ha_calendar_entity)
    .bind(&p.roles)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn audit(
    pool: &SqlitePool,
    at: Millis,
    person: Option<&str>,
    entity: &str,
    entity_id: &str,
    change: &serde_json::Value,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO audit_log (at, person_id, entity, entity_id, change_json) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(at)
    .bind(person)
    .bind(entity)
    .bind(entity_id)
    .bind(change.to_string())
    .execute(pool)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ChainRow {
    pub slug: String,
    pub name: String,
    pub targets_json: String,
    pub if_nobody: String,
    pub grafana_contact_point_uid: Option<String>,
    pub synced_at: Option<Millis>,
    pub builtin: bool,
}

impl ChainRow {
    pub fn chain(&self) -> Result<Chain> {
        let targets: Vec<Target> = serde_json::from_str(&self.targets_json)
            .with_context(|| format!("chain {} has bad targets", self.slug))?;
        Ok(Chain {
            slug: self.slug.clone(),
            name: self.name.clone(),
            targets,
            if_nobody: IfNobody::parse(&self.if_nobody),
        })
    }
}

pub async fn chain_rows(pool: &SqlitePool) -> Result<Vec<ChainRow>> {
    Ok(sqlx::query_as(
        "SELECT slug, name, targets_json, if_nobody, grafana_contact_point_uid, synced_at, builtin
         FROM chains ORDER BY id",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn chains(pool: &SqlitePool) -> Result<Vec<Chain>> {
    chain_rows(pool)
        .await?
        .iter()
        .map(ChainRow::chain)
        .collect()
}

pub async fn save_chain(pool: &SqlitePool, c: &Chain, builtin: bool) -> Result<()> {
    sqlx::query(
        "INSERT INTO chains (slug, name, targets_json, if_nobody, builtin) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(slug) DO UPDATE SET name = excluded.name,
            targets_json = excluded.targets_json, if_nobody = excluded.if_nobody",
    )
    .bind(&c.slug)
    .bind(&c.name)
    .bind(serde_json::to_string(&c.targets)?)
    .bind(c.if_nobody.as_str())
    .bind(builtin)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_chain_synced(pool: &SqlitePool, slug: &str, uid: &str, at: Millis) -> Result<()> {
    sqlx::query("UPDATE chains SET grafana_contact_point_uid = ?, synced_at = ? WHERE slug = ?")
        .bind(uid)
        .bind(at)
        .bind(slug)
        .execute(pool)
        .await?;
    Ok(())
}

/// First start: the ready-made chains and route settings (P8).
pub async fn seed(pool: &SqlitePool) -> Result<()> {
    if get_setting(pool, "seeded").await?.is_some() {
        return Ok(());
    }
    for c in builtin_chains() {
        save_chain(pool, &c, true).await?;
    }
    for (route, step, level) in BUILTIN_RAISES {
        sqlx::query("INSERT OR IGNORE INTO route_settings (route, raises_json) VALUES (?, ?)")
            .bind(route)
            .bind(serde_json::json!({ step.to_string(): level }).to_string())
            .execute(pool)
            .await?;
    }
    set_setting(pool, "seeded", "1").await
}

#[derive(Debug, Clone, Default)]
pub struct RouteSettings {
    pub ack_timeout_minutes: Option<i64>,
    /// step (1-based) → level it raises the alarm to.
    pub raises: std::collections::HashMap<usize, u8>,
}

pub async fn route_settings(pool: &SqlitePool, route: &str) -> Result<RouteSettings> {
    let row: Option<(Option<i64>, String)> = sqlx::query_as(
        "SELECT ack_timeout_minutes, raises_json FROM route_settings WHERE route = ?",
    )
    .bind(route)
    .fetch_optional(pool)
    .await?;
    let Some((ack_timeout_minutes, raises_json)) = row else {
        return Ok(RouteSettings::default());
    };
    let raw: std::collections::HashMap<String, u8> =
        serde_json::from_str(&raises_json).unwrap_or_default();
    Ok(RouteSettings {
        ack_timeout_minutes,
        raises: raw
            .into_iter()
            .filter_map(|(k, v)| Some((k.parse().ok()?, v)))
            .collect(),
    })
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct AlarmRow {
    pub id: i64,
    pub label_key: String,
    pub grafana_fingerprint: Option<String>,
    pub alertname: String,
    pub title: String,
    pub labels_json: String,
    pub annotations_json: String,
    pub level: i64,
    pub original_level: i64,
    pub route: String,
    pub kind: String,
    pub person: Option<String>,
    pub backup: Option<String>,
    pub depends: Option<String>,
    pub state: String,
    pub current_step: i64,
    pub held: bool,
    pub waiting: bool,
    pub is_drill: bool,
    pub source_firing: bool,
    pub repeat_interval_ms: Option<i64>,
    pub fired_at: Millis,
    pub first_acked_at: Option<Millis>,
    pub resolved_at: Option<Millis>,
    pub resolved_by: Option<String>,
    pub silence_id: Option<String>,
}

impl AlarmRow {
    pub fn level(&self) -> lockdown_protocol::Level {
        lockdown_protocol::Level::from_number(self.level)
            .unwrap_or(lockdown_protocol::Level::Warning)
    }
    pub fn state(&self) -> lockdown_protocol::AlarmState {
        self.state
            .parse()
            .unwrap_or(lockdown_protocol::AlarmState::Triggered)
    }
    pub fn is_active(&self) -> bool {
        self.state != "resolved"
    }
    pub fn labels(&self) -> crate::grafana::Labels {
        serde_json::from_str(&self.labels_json).unwrap_or_default()
    }
}

pub const ALARM_COLS: &str = "id, label_key, grafana_fingerprint, alertname, title, labels_json,
    annotations_json, level, original_level, route, kind, person, backup, depends, state,
    current_step, held, waiting, is_drill, source_firing, repeat_interval_ms, fired_at,
    first_acked_at, resolved_at, resolved_by, silence_id";

pub async fn alarm(pool: &SqlitePool, id: i64) -> Result<Option<AlarmRow>> {
    Ok(
        sqlx::query_as(&format!("SELECT {ALARM_COLS} FROM alarms WHERE id = ?"))
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn active_alarms(pool: &SqlitePool) -> Result<Vec<AlarmRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {ALARM_COLS} FROM alarms WHERE state != 'resolved' ORDER BY level DESC, fired_at"
    ))
    .fetch_all(pool)
    .await?)
}

pub async fn recent_alarms(pool: &SqlitePool, limit: i64) -> Result<Vec<AlarmRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {ALARM_COLS} FROM alarms ORDER BY fired_at DESC LIMIT ?"
    ))
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct EventRow {
    pub at: Millis,
    pub actor_person_id: Option<String>,
    pub device_id: Option<String>,
    pub action: String,
    pub reason: Option<String>,
    pub note: Option<String>,
    pub data_json: Option<String>,
}

pub async fn alarm_events(pool: &SqlitePool, alarm_id: i64) -> Result<Vec<EventRow>> {
    Ok(sqlx::query_as(
        "SELECT at, actor_person_id, device_id, action, reason, note, data_json
         FROM alarm_events WHERE alarm_id = ? ORDER BY at, id",
    )
    .bind(alarm_id)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct DeliveryRow {
    pub person_id: String,
    pub device_id: Option<String>,
    pub channel: String,
    pub step: i64,
    pub level: i64,
    pub kind: String,
    pub sent_at: Millis,
    pub outcome: String,
    pub error: Option<String>,
}

pub async fn deliveries(pool: &SqlitePool, alarm_id: i64) -> Result<Vec<DeliveryRow>> {
    Ok(sqlx::query_as(
        "SELECT person_id, device_id, channel, step, level, kind, sent_at, outcome, error
         FROM deliveries WHERE alarm_id = ? ORDER BY sent_at, id",
    )
    .bind(alarm_id)
    .fetch_all(pool)
    .await?)
}

pub async fn acks(pool: &SqlitePool, alarm_id: i64) -> Result<Vec<(String, Millis)>> {
    Ok(sqlx::query_as(
        "SELECT person_id, acked_at FROM alarm_acks WHERE alarm_id = ? ORDER BY acked_at",
    )
    .bind(alarm_id)
    .fetch_all(pool)
    .await?)
}
