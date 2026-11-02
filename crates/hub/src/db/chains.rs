//! Chains, route settings and first-start seeding.

use super::*;

pub async fn save_route_settings(
    pool: &SqlitePool,
    route: &str,
    ack_timeout_minutes: Option<i64>,
    raises: &std::collections::HashMap<usize, u8>,
) -> Result<()> {
    let raw: std::collections::BTreeMap<String, u8> =
        raises.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    sqlx::query(
        "INSERT INTO route_settings (route, ack_timeout_minutes, raises_json) VALUES (?, ?, ?)
         ON CONFLICT(route) DO UPDATE SET ack_timeout_minutes = excluded.ack_timeout_minutes,
            raises_json = excluded.raises_json",
    )
    .bind(route)
    .bind(ack_timeout_minutes)
    .bind(serde_json::to_string(&raw)?)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_chain(pool: &SqlitePool, slug: &str) -> Result<()> {
    sqlx::query("DELETE FROM chains WHERE slug = ? AND builtin = 0")
        .bind(slug)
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
