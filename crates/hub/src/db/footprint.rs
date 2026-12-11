//! What deleting something would take with it, counted for the confirm
//! page (V55), so nobody deletes a lot of history by accident.

use anyhow::Result;
use sqlx::SqlitePool;

/// One line of the confirm page: how many, and of what ("3 integrations").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Count {
    pub n: i64,
    pub what: String,
}

/// What a service's deletion takes. Each query binds the service ID as ?1.
const SERVICE: [(&str, &str, &str); 6] = [
    ("SELECT COUNT(*) FROM incidents WHERE service_id = ?1", "incident", "incidents"),
    ("SELECT COUNT(*) FROM alerts WHERE service_id = ?1", "alert", "alerts"),
    ("SELECT COUNT(*) FROM log_entries l JOIN incidents i ON i.number = l.incident WHERE i.service_id = ?1",
        "timeline line", "timeline lines"),
    ("SELECT COUNT(*) FROM integrations WHERE service_id = ?1", "integration and its key", "integrations and their keys"),
    ("SELECT COUNT(*) FROM suppressed_alerts WHERE service_id = ?1", "held-back alert", "held-back alerts"),
    ("SELECT COUNT(*) FROM maintenance_windows w WHERE NOT w.all_services
        AND w.id IN (SELECT window_id FROM maintenance_services WHERE service_id = ?1)
        AND w.id NOT IN (SELECT window_id FROM maintenance_services WHERE service_id != ?1)",
        "maintenance window that covered only it", "maintenance windows that covered only it"),
];

/// What a person's deletion takes. Each query binds the person ID as ?1.
const PERSON: [(&str, &str, &str); 6] = [
    (
        "SELECT COUNT(*) FROM devices WHERE person_id = ?1",
        "paired computer",
        "paired computers",
    ),
    (
        "SELECT COUNT(*) FROM contact_methods WHERE person_id = ?1 AND kind != 'desktop'",
        "other contact method",
        "other contact methods",
    ),
    (
        "SELECT COUNT(*) FROM notification_rules WHERE person_id = ?1",
        "notification rule",
        "notification rules",
    ),
    (
        "SELECT COUNT(*) FROM api_tokens WHERE person_id = ?1",
        "API token",
        "API tokens",
    ),
    (
        "SELECT COUNT(*) FROM layer_targets WHERE person_id = ?1",
        "place in an escalation policy",
        "places in escalation policies",
    ),
    (
        "SELECT COUNT(*) FROM incident_assignees WHERE person_id = ?1",
        "incident assignment",
        "incident assignments",
    ),
];

async fn count(pool: &SqlitePool, id: i64, list: &[(&str, &str, &str)]) -> Result<Vec<Count>> {
    let mut out = vec![];
    for (sql, one, many) in list {
        let n: i64 = sqlx::query_scalar(sql).bind(id).fetch_one(pool).await?;
        if n > 0 {
            let what = if n == 1 { one } else { many };
            out.push(Count {
                n,
                what: what.to_string(),
            });
        }
    }
    Ok(out)
}

pub async fn service_footprint(pool: &SqlitePool, id: i64) -> Result<Vec<Count>> {
    count(pool, id, &SERVICE).await
}

pub async fn person_footprint(pool: &SqlitePool, id: i64) -> Result<Vec<Count>> {
    count(pool, id, &PERSON).await
}

/// The service's incidents that are still open: (number, title).
pub async fn open_incidents_of(pool: &SqlitePool, service: i64) -> Result<Vec<(i64, String)>> {
    Ok(sqlx::query_as(
        "SELECT number, title FROM incidents WHERE service_id = ? AND status != 'resolved'
         ORDER BY number",
    )
    .bind(service)
    .fetch_all(pool)
    .await?)
}

/// How many timeline lines name this person; they stay, unlinked.
pub async fn person_lines(pool: &SqlitePool, id: i64) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT COUNT(*) FROM log_entries WHERE person_id = ?")
            .bind(id)
            .fetch_one(pool)
            .await?,
    )
}
