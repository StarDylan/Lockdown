//! Alarms, their timeline events, deliveries and acks.

use super::*;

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
    pub policy: String,
    pub kind: String,
    pub person: Option<String>,
    pub backup: Option<String>,
    pub depends: Option<String>,
    pub state: String,
    pub current_layer: i64,
    pub held: bool,
    pub is_drill: bool,
    pub source_firing: bool,
    pub fired_at: Millis,
    pub first_acked_at: Option<Millis>,
    pub resolved_at: Option<Millis>,
    pub resolved_by: Option<String>,
    pub silence_id: Option<String>,
    /// The alarm's one shared note (D57).
    pub note: Option<String>,
}

impl AlarmRow {
    pub fn level(&self) -> lockdown_protocol::Level {
        lockdown_protocol::Level::from_number(self.level)
            .unwrap_or(lockdown_protocol::Level::Medium)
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
    annotations_json, level, original_level, policy, kind, person, backup, depends, state,
    current_layer, held, is_drill, source_firing, fired_at,
    first_acked_at, resolved_at, resolved_by, silence_id, note";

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
    pub layer: i64,
    pub level: i64,
    pub kind: String,
    pub sent_at: Millis,
    pub outcome: String,
    pub error: Option<String>,
}

pub async fn deliveries(pool: &SqlitePool, alarm_id: i64) -> Result<Vec<DeliveryRow>> {
    Ok(sqlx::query_as(
        "SELECT person_id, device_id, channel, layer, level, kind, sent_at, outcome, error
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

/// Everyone the alarm's layers have reached, with the layer, in order.
pub async fn alarm_people(pool: &SqlitePool, alarm_id: i64) -> Result<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT person_id, layer FROM alarm_people WHERE alarm_id = ? ORDER BY reached_at, person_id",
    )
    .bind(alarm_id)
    .fetch_all(pool)
    .await?)
}
