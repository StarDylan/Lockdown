//! Deleting incidents, services and people as if they never existed (V55).
//! Their rows go, with everything that hangs off them. Only resolved
//! incidents can be deleted, so nobody is still being told about one, and a
//! deleted incident's number is never handed out again.

use super::{Engine, Tx};
use crate::db;
use anyhow::{bail, Result};

/// Opens an incident with the next number: one past the highest there is or
/// ever was, so a deleted incident's number isn't reused. Binds the
/// service, title, urgency and time.
pub(super) const INSERT_INCIDENT: &str =
    "INSERT INTO incidents (number, service_id, title, status, urgency, created_at)
     VALUES (MAX(COALESCE((SELECT MAX(number) FROM incidents), 0),
                 COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'last_incident'), 0)) + 1,
             ?, ?, 'triggered', ?, ?)";

/// What hangs off an incident, deleted before it.
const INCIDENT_ROWS: [&str; 8] = [
    "DELETE FROM jobs WHERE incident = ?",
    "DELETE FROM held WHERE incident = ?",
    "DELETE FROM deliveries WHERE incident = ?",
    "DELETE FROM log_entries WHERE incident = ?",
    "DELETE FROM incident_assignees WHERE incident = ?",
    "DELETE FROM alerts WHERE incident = ?",
    "UPDATE incidents SET merged_into = NULL WHERE merged_into = ?",
    "DELETE FROM incidents WHERE number = ?",
];

/// What belongs to a person, deleted before them. Incident timelines keep
/// what they did and wrote, no longer linked to them. Rules go before
/// contact methods, and the person goes last.
const PERSON_ROWS: [&str; 16] = [
    "DELETE FROM jobs WHERE person_id = ?",
    "DELETE FROM held WHERE person_id = ?",
    "DELETE FROM deliveries WHERE person_id = ?",
    "DELETE FROM incident_assignees WHERE person_id = ?",
    "UPDATE log_entries SET person_id = NULL WHERE person_id = ?",
    "UPDATE incidents SET acknowledged_by = NULL WHERE acknowledged_by = ?",
    "UPDATE maintenance_windows SET created_by = NULL WHERE created_by = ?",
    "DELETE FROM layer_targets WHERE person_id = ?",
    "DELETE FROM presence_sources WHERE person_id = ?",
    "DELETE FROM notification_rules WHERE person_id = ?",
    "DELETE FROM contact_methods WHERE person_id = ?",
    "DELETE FROM api_tokens WHERE person_id = ?",
    "DELETE FROM sessions WHERE person_id = ?",
    "DELETE FROM devices WHERE person_id = ?",
    "UPDATE audit_log SET person_id = NULL WHERE person_id = ?",
    "DELETE FROM people WHERE id = ?",
];

impl Engine {
    /// Deletes these incidents, all of which must be resolved. Returns how
    /// many there were.
    pub async fn delete_incidents(&self, numbers: &[i64]) -> Result<usize> {
        let w = self.write.lock().await;
        let mut tx = self.db.begin().await?;
        let gone = purge(&mut tx, numbers).await?;
        tx.commit().await?;
        drop(w);
        let count = gone.len();
        self.announce(gone);
        Ok(count)
    }

    /// Deletes a service with its incidents (all resolved), its alerts (also
    /// ones merged into other services' incidents), integrations,
    /// held-back alerts, and the maintenance windows that covered only it.
    pub async fn delete_service(&self, id: i64) -> Result<()> {
        let w = self.write.lock().await;
        let mut tx = self.db.begin().await?;
        if !exists(&mut tx, "SELECT 1 FROM services WHERE id = ?", id).await? {
            bail!("there's no such service");
        }
        let numbers: Vec<i64> =
            sqlx::query_scalar("SELECT number FROM incidents WHERE service_id = ?")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;
        let mut touched = purge(&mut tx, &numbers).await?;
        touched.extend(
            sqlx::query_scalar::<_, i64>(
                "SELECT DISTINCT incident FROM alerts WHERE service_id = ?",
            )
            .bind(id)
            .fetch_all(&mut *tx)
            .await?,
        );
        let keys: Vec<i64> = sqlx::query_scalar("SELECT id FROM integrations WHERE service_id = ?")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
        for k in keys {
            db::forget(&mut *tx, "integration", &k.to_string()).await?;
        }
        db::forget(&mut *tx, "service", &id.to_string()).await?;
        for sql in [
            "DELETE FROM alerts WHERE service_id = ?",
            "DELETE FROM suppressed_alerts WHERE service_id = ?",
            "DELETE FROM maintenance_windows WHERE NOT all_services
               AND id IN (SELECT window_id FROM maintenance_services WHERE service_id = ?1)
               AND id NOT IN (SELECT window_id FROM maintenance_services WHERE service_id != ?1)",
            "DELETE FROM maintenance_services WHERE service_id = ?",
            "DELETE FROM integrations WHERE service_id = ?",
            "DELETE FROM services WHERE id = ?",
        ] {
            sqlx::query(sql).bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        drop(w);
        touched.push(0);
        self.announce(touched);
        self.kick();
        Ok(())
    }

    /// Deletes a person and everything that's theirs: sign-ins, computers,
    /// API tokens, contact methods, rules, presence, their places in
    /// escalation policies and assignments, and their notifications.
    /// Returns the IDs of their computers, which the caller disconnects.
    pub async fn delete_person(&self, id: i64) -> Result<Vec<String>> {
        let w = self.write.lock().await;
        let mut tx = self.db.begin().await?;
        if !exists(&mut tx, "SELECT 1 FROM people WHERE id = ?", id).await? {
            bail!("there's no such person");
        }
        let mut touched: Vec<i64> = sqlx::query_scalar(
            "SELECT incident FROM incident_assignees WHERE person_id = ?1
             UNION SELECT incident FROM deliveries WHERE person_id = ?1",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let computers: Vec<String> =
            sqlx::query_scalar("SELECT id FROM devices WHERE person_id = ?")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;
        let tokens: Vec<i64> = sqlx::query_scalar("SELECT id FROM api_tokens WHERE person_id = ?")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
        for d in &computers {
            db::forget(&mut *tx, "device", d).await?;
        }
        for t in tokens {
            db::forget(&mut *tx, "api_token", &t.to_string()).await?;
        }
        db::forget(&mut *tx, "person", &id.to_string()).await?;
        for sql in PERSON_ROWS {
            sqlx::query(sql).bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        drop(w);
        touched.push(0);
        self.announce(touched);
        self.kick();
        Ok(computers)
    }

    /// Tells everyone following along that setup changed (a service was
    /// added or renamed), so Home Assistant's entities follow.
    pub fn setup_changed(&self) {
        self.announce([0]);
    }
}

async fn exists(tx: &mut Tx<'_>, sql: &str, id: i64) -> Result<bool> {
    let row: Option<i64> = sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
    Ok(row.is_some())
}

/// Deletes the incidents that exist and returns their numbers. Refuses, and
/// deletes nothing, if any is still open.
async fn purge(tx: &mut Tx<'_>, numbers: &[i64]) -> Result<Vec<i64>> {
    let mut gone: Vec<i64> = vec![];
    let mut open = vec![];
    for &n in numbers {
        let status: Option<String> =
            sqlx::query_scalar("SELECT status FROM incidents WHERE number = ?")
                .bind(n)
                .fetch_optional(&mut **tx)
                .await?;
        match status.as_deref() {
            None => {}
            Some("resolved") => gone.push(n),
            Some(_) => open.push(format!("#{n}")),
        }
    }
    if !open.is_empty() {
        bail!("resolve {} first", open.join(", "));
    }
    gone.sort_unstable();
    gone.dedup();
    for &n in &gone {
        for sql in INCIDENT_ROWS {
            sqlx::query(sql).bind(n).execute(&mut **tx).await?;
        }
    }
    if let Some(top) = gone.last() {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('last_incident', ?1)
             ON CONFLICT (key) DO UPDATE
             SET value = MAX(CAST(value AS INTEGER), CAST(?1 AS INTEGER))",
        )
        .bind(top.to_string())
        .execute(&mut **tx)
        .await?;
    }
    Ok(gone)
}
