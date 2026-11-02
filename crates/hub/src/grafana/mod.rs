//! Grafana: the webhook the hub receives, and the HTTP API the hub calls.

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Labels = BTreeMap<String, String>;

/// Grafana's webhook contact point body (only the fields the hub uses).
#[derive(Debug, Clone, Deserialize)]
pub struct WebhookPayload {
    #[serde(default)]
    pub alerts: Vec<WebhookAlert>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookAlert {
    pub status: String,
    #[serde(default)]
    pub labels: Labels,
    #[serde(default)]
    pub annotations: Labels,
    #[serde(default)]
    pub fingerprint: Option<String>,
}

/// One alert from `/api/alertmanager/grafana/api/v2/alerts`.
#[derive(Debug, Clone, Deserialize)]
pub struct ActiveAlert {
    #[serde(default)]
    pub labels: Labels,
    #[serde(default)]
    pub annotations: Labels,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub status: ActiveAlertStatus,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveAlertStatus {
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub silenced_by: Vec<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub inhibited_by: Vec<String>,
}

impl ActiveAlertStatus {
    pub fn silenced(&self) -> bool {
        !self.silenced_by.is_empty()
    }
    /// Suppressed without a silence: a mute timing (quiet hours) or inhibition.
    pub fn muted(&self) -> bool {
        self.state == "suppressed" && !self.silenced()
    }
}

/// Labels that identify the alert series. Grafana's internal `__…__`
/// labels are left out because the webhook and the alerts API don't agree
/// on them.
pub fn public_labels(labels: &Labels) -> Labels {
    labels
        .iter()
        .filter(|(k, _)| !k.starts_with("__"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// A stable key for an alert series, the same from the webhook and from
/// the active alerts API.
pub fn label_key(labels: &Labels) -> String {
    let mut h = Sha256::new();
    for (k, v) in public_labels(labels) {
        h.update(k.as_bytes());
        h.update([0]);
        h.update(v.as_bytes());
        h.update([0]);
    }
    hex::encode(&h.finalize()[..12])
}

#[derive(Debug, Clone, Serialize)]
pub struct ContactPoint {
    pub uid: String,
    pub name: String,
    pub url: String,
    pub bearer: String,
}

/// What the engine and the sync code need from Grafana; faked in tests.
#[async_trait]
pub trait GrafanaOps: Send + Sync {
    async fn policy_tree(&self) -> Result<Value>;
    async fn put_policy_tree(&self, tree: &Value) -> Result<()>;
    /// The mute timings (time intervals), for quiet hours (P22).
    async fn mute_timings(&self) -> Result<Value>;
    /// Creates or updates a webhook contact point. Returns its uid.
    async fn upsert_contact_point(&self, cp: &ContactPoint) -> Result<String>;
    async fn delete_contact_point(&self, uid: &str) -> Result<()>;
    async fn active_alerts(&self) -> Result<Vec<ActiveAlert>>;
    /// Returns the silence id.
    async fn create_silence(
        &self,
        labels: &Labels,
        ends_at_ms: i64,
        comment: &str,
    ) -> Result<String>;
    async fn delete_silence(&self, id: &str) -> Result<()>;
    async fn annotate(&self, at_ms: i64, text: &str, tags: &[&str]) -> Result<()>;
}

mod client;
mod none;
pub use client::GrafanaClient;
pub use none::NoGrafana;

#[cfg(test)]
mod tests;
