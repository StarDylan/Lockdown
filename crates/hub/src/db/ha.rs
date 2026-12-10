//! The Home Assistant connection (homeassistant.md): its tokens, what HA
//! reported about itself, and where each person's presence comes from.

use super::{
    create_integration, hash_token, integration, random_token, ContactMethod, Integration,
};
use crate::time::{Millis, MINUTE};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqliteExecutor, SqlitePool};

/// What HA offers: notify services, scripts and entities usable for presence.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    #[serde(default)]
    pub notify: Vec<CatalogItem>,
    #[serde(default)]
    pub scripts: Vec<CatalogItem>,
    #[serde(default)]
    pub entities: Vec<CatalogItem>,
}

/// `notify.mobile_app_dylans_iphone` "Dylan's iPhone", or `person.dylan` "Dylan".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// A phone with the companion app, so it takes pushes with buttons.
    #[serde(default)]
    pub mobile: bool,
}

impl CatalogItem {
    /// The friendly name, or the ID when HA gave none.
    pub fn label(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
}

impl Catalog {
    /// Phones, then other notify services.
    pub fn phones(&self) -> impl Iterator<Item = &CatalogItem> {
        self.notify.iter().filter(|n| n.mobile)
    }
    pub fn others(&self) -> impl Iterator<Item = &CatalogItem> {
        self.notify.iter().filter(|n| !n.mobile)
    }
    pub fn name_of(&self, id: &str) -> Option<&str> {
        self.notify
            .iter()
            .chain(&self.scripts)
            .chain(&self.entities)
            .find(|i| i.id == id)
            .map(|i| i.label())
    }
}

#[derive(Debug, Clone, FromRow)]
struct LinkRow {
    setup_expires_at: Option<Millis>,
    token_hash: Option<String>,
    connected_at: Option<Millis>,
    last_seen_at: Option<Millis>,
    ha_version: Option<String>,
    integration_version: Option<String>,
    catalog: String,
}

#[derive(Debug, Clone, Default)]
pub struct HaLink {
    /// The integration has swapped its connection token for a long-lived one.
    pub linked: bool,
    /// A connection token is waiting to be used, until this time.
    pub setup_until: Option<Millis>,
    pub connected_at: Option<Millis>,
    pub last_seen_at: Option<Millis>,
    pub ha_version: Option<String>,
    pub integration_version: Option<String>,
    pub catalog: Catalog,
}

pub async fn ha_link<'e>(db: impl SqliteExecutor<'e>) -> Result<HaLink> {
    let r: LinkRow = sqlx::query_as(
        "SELECT setup_expires_at, token_hash, connected_at, last_seen_at, ha_version,
                integration_version, catalog FROM ha_link WHERE id = 1",
    )
    .fetch_one(db)
    .await?;
    Ok(HaLink {
        linked: r.token_hash.is_some(),
        setup_until: r.setup_expires_at,
        connected_at: r.connected_at,
        last_seen_at: r.last_seen_at,
        ha_version: r.ha_version,
        integration_version: r.integration_version,
        catalog: serde_json::from_str(&r.catalog).unwrap_or_default(),
    })
}

/// How long a connection token from the hub page works.
pub const SETUP_VALID: Millis = 60 * MINUTE;

/// A new one-time connection token, shown once on the hub page.
pub async fn new_setup_token(pool: &SqlitePool, now: Millis) -> Result<String> {
    let token = format!("ldha_setup_{}", &random_token()[..32]);
    sqlx::query("UPDATE ha_link SET setup_hash = ?, setup_expires_at = ? WHERE id = 1")
        .bind(hash_token(&token))
        .bind(now + SETUP_VALID)
        .execute(pool)
        .await?;
    Ok(token)
}

/// Swaps a connection token for a long-lived one, which replaces any
/// earlier one. `None` if the token is wrong, used or too old.
pub async fn redeem_setup_token(
    pool: &SqlitePool,
    token: &str,
    now: Millis,
) -> Result<Option<String>> {
    let mut tx = pool.begin().await?;
    let ok: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM ha_link WHERE id = 1 AND setup_hash = ? AND setup_expires_at > ?",
    )
    .bind(hash_token(token.trim()))
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    if ok.is_none() {
        return Ok(None);
    }
    let long = format!("ldha_{}", random_token());
    sqlx::query(
        "UPDATE ha_link SET setup_hash = NULL, setup_expires_at = NULL, token_hash = ? WHERE id = 1",
    )
    .bind(hash_token(&long))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(long))
}

pub async fn ha_token_ok(pool: &SqlitePool, token: &str) -> Result<bool> {
    let ok: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM ha_link WHERE id = 1 AND token_hash = ?")
            .bind(hash_token(token.trim()))
            .fetch_optional(pool)
            .await?;
    Ok(ok.is_some())
}

/// Forgets both tokens, so HA has to be connected again.
pub async fn unlink_ha(pool: &SqlitePool) -> Result<()> {
    sqlx::query(
        "UPDATE ha_link SET setup_hash = NULL, setup_expires_at = NULL, token_hash = NULL,
         connected_at = NULL WHERE id = 1",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// HA said hello: records when and which versions.
pub async fn ha_hello(pool: &SqlitePool, now: Millis, ha: &str, integration: &str) -> Result<()> {
    sqlx::query(
        "UPDATE ha_link SET connected_at = ?1, last_seen_at = ?1, ha_version = ?2,
         integration_version = ?3 WHERE id = 1",
    )
    .bind(now)
    .bind(ha)
    .bind(integration)
    .execute(pool)
    .await?;
    Ok(())
}

/// The connection closed.
pub async fn ha_gone(pool: &SqlitePool, now: Millis) -> Result<()> {
    sqlx::query("UPDATE ha_link SET connected_at = NULL, last_seen_at = ? WHERE id = 1")
        .bind(now)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn save_catalog(pool: &SqlitePool, c: &Catalog) -> Result<()> {
    sqlx::query("UPDATE ha_link SET catalog = ? WHERE id = 1")
        .bind(serde_json::to_string(c)?)
        .execute(pool)
        .await?;
    Ok(())
}

/// The contact method a push action came from.
pub async fn contact_method_by_address(
    pool: &SqlitePool,
    kind: &str,
    address: &str,
) -> Result<Option<ContactMethod>> {
    Ok(sqlx::query_as(
        "SELECT id, person_id, kind, name, address, created_at, last_used_at FROM contact_methods
         WHERE kind = ? AND address = ? ORDER BY id LIMIT 1",
    )
    .bind(kind)
    .bind(address)
    .fetch_optional(pool)
    .await?)
}

/// The service's Home Assistant integration, made the first time it's needed.
pub async fn ha_integration(pool: &SqlitePool, service: i64, now: Millis) -> Result<Integration> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM integrations WHERE service_id = ? AND kind = 'home_assistant' ORDER BY id LIMIT 1",
    )
    .bind(service)
    .fetch_optional(pool)
    .await?;
    let id = match found {
        Some(id) => id,
        None => {
            create_integration(pool, service, "Home Assistant", "home_assistant", now)
                .await?
                .0
        }
    };
    integration(pool, id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("integration {id} vanished"))
}
