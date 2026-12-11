//! Escalation policies: layers of people, and a repeat count (notifications.md).

use crate::model::{Condition, IfUnknown};
use crate::time::Millis;
use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, SqliteExecutor, SqlitePool};

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Policy {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub repeat_count: i64,
    pub created_at: Millis,
}

#[derive(Debug, Clone, Serialize)]
pub struct Layer {
    pub id: i64,
    pub delay_min: i64,
    pub everyone: bool,
    /// (person ID, name), by name.
    pub people: Vec<(i64, String)>,
    /// "Only if": each person on the layer is assigned only if these hold.
    pub conditions: Vec<Condition>,
    pub if_unknown: IfUnknown,
}

impl Layer {
    /// "Dylan, Sam", or "Everyone".
    pub fn targets(&self) -> String {
        if self.everyone {
            return "Everyone".into();
        }
        if self.people.is_empty() {
            return "Nobody".into();
        }
        let names: Vec<&str> = self.people.iter().map(|(_, n)| n.as_str()).collect();
        names.join(", ")
    }
    pub fn has(&self, person: i64) -> bool {
        self.everyone || self.people.iter().any(|(id, _)| *id == person)
    }
    /// "only if home and awake", or "" with no conditions.
    pub fn only_if(&self) -> String {
        if self.conditions.is_empty() {
            return String::new();
        }
        let cs: Vec<&str> = self.conditions.iter().map(|c| c.phrase()).collect();
        let wait = match self.if_unknown {
            IfUnknown::Wait => "; if unknown, waits until it's known",
            IfUnknown::Notify => "; if unknown, assigns anyway",
        };
        format!("only if {}{wait}", cs.join(" and "))
    }
}

/// What the policy form saves.
#[derive(Debug, Clone, Default)]
pub struct PolicyFields {
    pub name: String,
    pub description: String,
    pub repeat_count: i64,
    pub layers: Vec<LayerFields>,
}

#[derive(Debug, Clone)]
pub struct LayerFields {
    pub delay_min: i64,
    pub everyone: bool,
    pub people: Vec<i64>,
    pub conditions: Vec<Condition>,
    pub if_unknown: IfUnknown,
}

impl LayerFields {
    /// For the form's "Only if" table.
    pub fn condition_rows(&self) -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
        Condition::rows(&self.conditions)
    }
    pub fn waits(&self) -> bool {
        self.if_unknown == IfUnknown::Wait
    }
}

const COLS: &str = "id, name, description, repeat_count, created_at";

pub async fn policies(pool: &SqlitePool) -> Result<Vec<Policy>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM escalation_policies ORDER BY name"
    ))
    .fetch_all(pool)
    .await?)
}

pub async fn policy<'e>(db: impl SqliteExecutor<'e>, id: i64) -> Result<Option<Policy>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM escalation_policies WHERE id = ?"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?)
}

pub async fn policy_by_name(pool: &SqlitePool, name: &str) -> Result<Option<Policy>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM escalation_policies WHERE name = ?"
    ))
    .bind(name.trim())
    .fetch_optional(pool)
    .await?)
}

/// One row of the layers query: layer ID, delay, everyone, conditions,
/// if unknown, person ID and name.
type LayerRow = (i64, i64, bool, String, String, Option<i64>, Option<String>);

/// A policy's layers in order, each with its people.
pub async fn layers<'e>(db: impl SqliteExecutor<'e>, policy: i64) -> Result<Vec<Layer>> {
    let rows: Vec<LayerRow> = sqlx::query_as(
        "SELECT l.id, l.delay_min, l.everyone, l.conditions, l.if_unknown, p.id, p.name
         FROM policy_layers l
         LEFT JOIN layer_targets t ON t.layer_id = l.id LEFT JOIN people p ON p.id = t.person_id
         WHERE l.policy_id = ? ORDER BY l.position, l.id, p.name",
    )
    .bind(policy)
    .fetch_all(db)
    .await?;
    let mut out: Vec<Layer> = vec![];
    for (id, delay_min, everyone, conditions, if_unknown, pid, pname) in rows {
        if out.last().map(|l| l.id) != Some(id) {
            out.push(Layer {
                id,
                delay_min,
                everyone,
                people: vec![],
                conditions: Condition::parse_list(&conditions),
                if_unknown: IfUnknown::parse(&if_unknown),
            });
        }
        if let (Some(pid), Some(name), Some(l)) = (pid, pname, out.last_mut()) {
            l.people.push((pid, name));
        }
    }
    Ok(out)
}

pub async fn create_policy(pool: &SqlitePool, f: &PolicyFields, now: Millis) -> Result<i64> {
    let mut tx = pool.begin().await?;
    let id = sqlx::query(
        "INSERT INTO escalation_policies (name, description, repeat_count, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(&f.name)
    .bind(&f.description)
    .bind(f.repeat_count)
    .bind(now)
    .execute(&mut *tx)
    .await?
    .last_insert_rowid();
    write_layers(&mut tx, id, &f.layers).await?;
    tx.commit().await?;
    Ok(id)
}

/// Saves the fields and replaces every layer.
pub async fn update_policy(pool: &SqlitePool, id: i64, f: &PolicyFields) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE escalation_policies SET name = ?, description = ?, repeat_count = ? WHERE id = ?",
    )
    .bind(&f.name)
    .bind(&f.description)
    .bind(f.repeat_count)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM policy_layers WHERE policy_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    write_layers(&mut tx, id, &f.layers).await?;
    tx.commit().await?;
    Ok(())
}

async fn write_layers(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    policy: i64,
    layers: &[LayerFields],
) -> Result<()> {
    for (pos, l) in layers.iter().enumerate() {
        let lid = sqlx::query(
            "INSERT INTO policy_layers (policy_id, position, delay_min, everyone, conditions, if_unknown)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(policy)
        .bind(pos as i64)
        .bind(l.delay_min)
        .bind(l.everyone)
        .bind(Condition::format_list(&l.conditions))
        .bind(l.if_unknown.as_str())
        .execute(&mut **tx)
        .await?
        .last_insert_rowid();
        for p in &l.people {
            sqlx::query("INSERT OR IGNORE INTO layer_targets (layer_id, person_id) VALUES (?, ?)")
                .bind(lid)
                .bind(p)
                .execute(&mut **tx)
                .await?;
        }
    }
    Ok(())
}

pub async fn delete_policy(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM escalation_policies WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The services that use a policy: (ID, name).
pub async fn policy_services(pool: &SqlitePool, policy: i64) -> Result<Vec<(i64, String)>> {
    Ok(
        sqlx::query_as("SELECT id, name FROM services WHERE policy_id = ? ORDER BY name")
            .bind(policy)
            .fetch_all(pool)
            .await?,
    )
}

/// Which layer of which policy each person is on: (policy ID, policy name,
/// layer number from 1). Layers for Everyone count for everybody.
pub async fn person_policies(pool: &SqlitePool, person: i64) -> Result<Vec<(i64, String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT e.id, e.name, MIN(l.position) + 1 FROM escalation_policies e
         JOIN policy_layers l ON l.policy_id = e.id
         WHERE l.everyone = 1 OR EXISTS (SELECT 1 FROM layer_targets t WHERE t.layer_id = l.id AND t.person_id = ?)
         GROUP BY e.id ORDER BY e.name",
    )
    .bind(person)
    .fetch_all(pool)
    .await?)
}

/// Adds a person to one layer of a policy (`layer` counts from 1), from
/// their profile. Returns false if the policy has no such layer.
pub async fn add_to_layer(pool: &SqlitePool, policy: i64, layer: i64, person: i64) -> Result<bool> {
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM policy_layers WHERE policy_id = ? ORDER BY position, id LIMIT 1 OFFSET ?",
    )
    .bind(policy)
    .bind(layer - 1)
    .fetch_optional(pool)
    .await?;
    let Some(id) = id else { return Ok(false) };
    sqlx::query("INSERT OR IGNORE INTO layer_targets (layer_id, person_id) VALUES (?, ?)")
        .bind(id)
        .bind(person)
        .execute(pool)
        .await?;
    Ok(true)
}

/// Takes a person out of every layer of a policy that names them. Layers
/// set to Everyone still reach them.
pub async fn remove_from_policy(pool: &SqlitePool, policy: i64, person: i64) -> Result<()> {
    sqlx::query(
        "DELETE FROM layer_targets WHERE person_id = ?
           AND layer_id IN (SELECT id FROM policy_layers WHERE policy_id = ?)",
    )
    .bind(person)
    .bind(policy)
    .execute(pool)
    .await?;
    Ok(())
}
