//! Escalation policies, personal notification rules, and first-start
//! seeding (D55).

use super::*;
use crate::escalation::{builtin_policies, default_rules, Channel, Layer, Policy, Rule};
use lockdown_protocol::Level;

#[derive(Debug, Clone, FromRow)]
struct PolicyRow {
    slug: String,
    name: String,
    layers_json: String,
}

impl PolicyRow {
    fn policy(self) -> Result<Policy> {
        let layers: Vec<Layer> = serde_json::from_str(&self.layers_json)
            .with_context(|| format!("policy {} has bad layers", self.slug))?;
        Ok(Policy {
            slug: self.slug,
            name: self.name,
            layers,
        })
    }
}

pub async fn policies(pool: &SqlitePool) -> Result<Vec<Policy>> {
    let rows: Vec<PolicyRow> =
        sqlx::query_as("SELECT slug, name, layers_json FROM escalation_policies ORDER BY id")
            .fetch_all(pool)
            .await?;
    rows.into_iter().map(PolicyRow::policy).collect()
}

pub async fn policy(pool: &SqlitePool, slug: &str) -> Result<Option<Policy>> {
    let row: Option<PolicyRow> =
        sqlx::query_as("SELECT slug, name, layers_json FROM escalation_policies WHERE slug = ?")
            .bind(slug)
            .fetch_optional(pool)
            .await?;
    row.map(PolicyRow::policy).transpose()
}

pub async fn save_policy(pool: &SqlitePool, p: &Policy, builtin: bool) -> Result<()> {
    sqlx::query(
        "INSERT INTO escalation_policies (slug, name, layers_json, builtin) VALUES (?, ?, ?, ?)
         ON CONFLICT(slug) DO UPDATE SET name = excluded.name, layers_json = excluded.layers_json",
    )
    .bind(&p.slug)
    .bind(&p.name)
    .bind(serde_json::to_string(&p.layers)?)
    .bind(builtin)
    .execute(pool)
    .await?;
    Ok(())
}

/// Deletes a policy, except Household, which every alarm falls back to.
pub async fn delete_policy(pool: &SqlitePool, slug: &str) -> Result<()> {
    if slug == crate::escalation::DEFAULT_POLICY {
        anyhow::bail!("Household can't be deleted: alarms without a policy use it");
    }
    sqlx::query("DELETE FROM escalation_policies WHERE slug = ?")
        .bind(slug)
        .execute(pool)
        .await?;
    Ok(())
}

/// First start: the ready-made policies (P8).
pub async fn seed(pool: &SqlitePool) -> Result<()> {
    if get_setting(pool, "policies_seeded").await?.is_some() {
        return Ok(());
    }
    for p in builtin_policies() {
        save_policy(pool, &p, true).await?;
    }
    set_setting(pool, "policies_seeded", "1").await
}

/// A person's notification rules, by level then delay. The defaults are
/// written the first time they're needed, so a person who later deletes
/// all their rules for a level keeps it that way.
pub async fn rules(pool: &SqlitePool, person: &str) -> Result<Vec<Rule>> {
    let seeded: Option<bool> = sqlx::query_scalar("SELECT rules_seeded FROM people WHERE id = ?")
        .bind(person)
        .fetch_optional(pool)
        .await?;
    match seeded {
        None => return Ok(vec![]),
        Some(false) => {
            save_rules(pool, person, &default_rules()).await?;
        }
        Some(true) => {}
    }
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT level, delay_minutes, channel FROM notification_rules
         WHERE person_id = ? ORDER BY level DESC, delay_minutes, channel DESC, id",
    )
    .bind(person)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(level, delay_minutes, channel)| {
            Some(Rule {
                level: Level::from_number(level)?,
                delay_minutes,
                channel: Channel::parse(&channel)?,
            })
        })
        .collect())
}

/// Replaces all of a person's rules.
pub async fn save_rules(pool: &SqlitePool, person: &str, rules: &[Rule]) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM notification_rules WHERE person_id = ?")
        .bind(person)
        .execute(&mut *tx)
        .await?;
    for r in rules {
        sqlx::query(
            "INSERT INTO notification_rules (person_id, level, delay_minutes, channel)
             VALUES (?, ?, ?, ?)",
        )
        .bind(person)
        .bind(r.level.number())
        .bind(r.delay_minutes.max(0))
        .bind(r.channel.as_str())
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE people SET rules_seeded = 1 WHERE id = ?")
        .bind(person)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
