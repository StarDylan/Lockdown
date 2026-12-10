//! Incidents, alerts and timeline entries. The engine does every write,
//! inside a transaction, so these take any executor.

use crate::model::{Priority, Status, Urgency};
use crate::time::Millis;
use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, SqliteExecutor, SqlitePool};

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Incident {
    pub number: i64,
    pub service_id: i64,
    pub service_name: String,
    pub title: String,
    pub status: String,
    pub urgency: String,
    pub priority: Option<i64>,
    pub is_drill: bool,
    pub created_at: Millis,
    pub acknowledged_at: Option<Millis>,
    pub acknowledged_by: Option<i64>,
    pub acknowledged_by_name: Option<String>,
    pub resolved_at: Option<Millis>,
    pub last_note: Option<String>,
    pub alert_count: i64,
    /// Where the first alert came from: an integration kind, or `drill`/`manual`.
    pub source_kind: Option<String>,
    pub source_name: Option<String>,
    pub policy_id: Option<i64>,
    pub policy_name: Option<String>,
    /// The layer escalation has reached, from 0.
    pub layer: i64,
    pub cycle: i64,
    pub next_escalation_at: Option<Millis>,
    pub snoozed_until: Option<Millis>,
    pub merged_into: Option<i64>,
}

impl Incident {
    pub fn status(&self) -> Status {
        Status::parse(&self.status).unwrap_or(Status::Triggered)
    }
    pub fn urgency(&self) -> Urgency {
        Urgency::parse(&self.urgency).unwrap_or(Urgency::High)
    }
    pub fn priority(&self) -> Option<Priority> {
        Priority::from_db(self.priority)
    }
    pub fn is_open(&self) -> bool {
        self.status() != Status::Resolved
    }
}

const INCIDENT_SELECT: &str = "SELECT i.number, i.service_id, s.name AS service_name, i.title,
    i.status, i.urgency, i.priority, i.is_drill, i.created_at, i.acknowledged_at,
    i.acknowledged_by, p.name AS acknowledged_by_name, i.resolved_at, i.last_note,
    (SELECT COUNT(*) FROM alerts a WHERE a.incident = i.number) AS alert_count,
    (SELECT g.kind FROM alerts a JOIN integrations g ON g.id = a.integration_id
       WHERE a.incident = i.number ORDER BY a.id LIMIT 1) AS source_kind,
    (SELECT COALESCE(g.name, a.source) FROM alerts a LEFT JOIN integrations g ON g.id = a.integration_id
       WHERE a.incident = i.number ORDER BY a.id LIMIT 1) AS source_name,
    i.policy_id, e.name AS policy_name, i.layer, i.cycle, i.next_escalation_at, i.snoozed_until,
    i.merged_into
  FROM incidents i JOIN services s ON s.id = i.service_id
  LEFT JOIN people p ON p.id = i.acknowledged_by
  LEFT JOIN escalation_policies e ON e.id = i.policy_id";

/// Which incidents a list shows.
#[derive(Debug, Clone, Default)]
pub struct IncidentFilter {
    /// Empty means any status.
    pub statuses: Vec<Status>,
    pub urgency: Option<Urgency>,
    pub service: Option<i64>,
    pub since: Option<Millis>,
    /// Only incidents this person is assigned to.
    pub assigned_to: Option<i64>,
    pub limit: i64,
    pub offset: i64,
}

pub async fn incidents(pool: &SqlitePool, f: &IncidentFilter) -> Result<Vec<Incident>> {
    let statuses: Vec<&str> = f.statuses.iter().map(|s| s.as_str()).collect();
    Ok(sqlx::query_as(&format!(
        "{INCIDENT_SELECT}
         WHERE (?1 = '' OR instr(?1, ',' || i.status || ',') > 0)
           AND (?2 IS NULL OR i.urgency = ?2)
           AND (?3 IS NULL OR i.service_id = ?3)
           AND (?4 IS NULL OR i.created_at >= ?4 OR i.status != 'resolved')
           AND (?7 IS NULL OR EXISTS (SELECT 1 FROM incident_assignees x
                WHERE x.incident = i.number AND x.person_id = ?7))
         ORDER BY i.created_at DESC, i.number DESC LIMIT ?5 OFFSET ?6"
    ))
    .bind(if statuses.is_empty() {
        String::new()
    } else {
        format!(",{},", statuses.join(","))
    })
    .bind(f.urgency.map(|u| u.as_str()))
    .bind(f.service)
    .bind(f.since)
    .bind(f.limit.max(1))
    .bind(f.offset.max(0))
    .bind(f.assigned_to)
    .fetch_all(pool)
    .await?)
}

pub async fn incident<'e>(db: impl SqliteExecutor<'e>, number: i64) -> Result<Option<Incident>> {
    Ok(
        sqlx::query_as(&format!("{INCIDENT_SELECT} WHERE i.number = ?"))
            .bind(number)
            .fetch_optional(db)
            .await?,
    )
}

/// Open incidents by status, and resolved ones since a time.
#[derive(Debug, Clone, Copy, Default, FromRow, Serialize)]
pub struct Counts {
    pub triggered: i64,
    pub acknowledged: i64,
    pub resolved_since: i64,
    /// Open incidents assigned to the person looking.
    pub mine: i64,
}

pub async fn counts(pool: &SqlitePool, resolved_since: Millis, me: i64) -> Result<Counts> {
    Ok(sqlx::query_as(
        "SELECT COALESCE(SUM(status = 'triggered'), 0) AS triggered,
                COALESCE(SUM(status = 'acknowledged'), 0) AS acknowledged,
                COALESCE(SUM(status = 'resolved' AND resolved_at >= ?), 0) AS resolved_since,
                COALESCE(SUM(status != 'resolved' AND EXISTS (SELECT 1 FROM incident_assignees x
                  WHERE x.incident = number AND x.person_id = ?)), 0) AS mine
         FROM incidents",
    )
    .bind(resolved_since)
    .bind(me)
    .fetch_one(pool)
    .await?)
}

/// Open incidents per service: (service ID, triggered, acknowledged).
pub async fn open_by_service(pool: &SqlitePool) -> Result<Vec<(i64, i64, i64)>> {
    Ok(sqlx::query_as(
        "SELECT service_id, SUM(status = 'triggered'), SUM(status = 'acknowledged')
         FROM incidents WHERE status != 'resolved' GROUP BY service_id",
    )
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Alert {
    pub id: i64,
    pub incident: i64,
    pub service_id: i64,
    pub integration_id: Option<i64>,
    pub integration_kind: Option<String>,
    pub integration_name: Option<String>,
    pub dedup_key: String,
    pub title: String,
    pub source: String,
    pub severity: Option<String>,
    pub details_json: String,
    pub links_json: String,
    pub status: String,
    pub event_count: i64,
    pub created_at: Millis,
    pub last_event_at: Millis,
    pub resolved_at: Option<Millis>,
}

const ALERT_SELECT: &str = "SELECT a.id, a.incident, a.service_id, a.integration_id,
    g.kind AS integration_kind, g.name AS integration_name, a.dedup_key, a.title, a.source,
    a.severity, a.details_json, a.links_json, a.status, a.event_count, a.created_at,
    a.last_event_at, a.resolved_at
  FROM alerts a LEFT JOIN integrations g ON g.id = a.integration_id";

pub async fn alerts_for<'e>(db: impl SqliteExecutor<'e>, incident: i64) -> Result<Vec<Alert>> {
    Ok(sqlx::query_as(&format!(
        "{ALERT_SELECT} WHERE a.incident = ? ORDER BY a.created_at DESC, a.id DESC"
    ))
    .bind(incident)
    .fetch_all(db)
    .await?)
}

/// The triggered alert with this dedup key on this service, if there is one.
pub async fn open_alert<'e>(
    db: impl SqliteExecutor<'e>,
    service: i64,
    dedup: &str,
) -> Result<Option<Alert>> {
    Ok(sqlx::query_as(&format!(
        "{ALERT_SELECT} WHERE a.service_id = ? AND a.dedup_key = ? AND a.status = 'triggered'"
    ))
    .bind(service)
    .bind(dedup)
    .fetch_optional(db)
    .await?)
}

/// The service's recent incidents, newest first, for its Activity tab.
pub async fn service_incidents(
    pool: &SqlitePool,
    service: i64,
    limit: i64,
) -> Result<Vec<Incident>> {
    Ok(sqlx::query_as(&format!(
        "{INCIDENT_SELECT} WHERE i.service_id = ? ORDER BY i.created_at DESC, i.number DESC LIMIT ?"
    ))
    .bind(service)
    .bind(limit)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct LogEntry {
    pub id: i64,
    pub incident: i64,
    pub at: Millis,
    pub kind: String,
    pub person_id: Option<i64>,
    pub person_name: Option<String>,
    pub text: String,
    pub detail: Option<String>,
}

pub async fn timeline(pool: &SqlitePool, incident: i64) -> Result<Vec<LogEntry>> {
    Ok(sqlx::query_as(
        "SELECT l.id, l.incident, l.at, l.kind, l.person_id, p.name AS person_name, l.text, l.detail
         FROM log_entries l LEFT JOIN people p ON p.id = l.person_id
         WHERE l.incident = ? ORDER BY l.at DESC, l.id DESC",
    )
    .bind(incident)
    .fetch_all(pool)
    .await?)
}
