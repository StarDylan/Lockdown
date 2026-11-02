//! The hub without Grafana configured.

use super::{ActiveAlert, ContactPoint, GrafanaOps, Labels};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::Value;

/// Stands in when Grafana isn't configured, so the hub still starts.
pub struct NoGrafana;

#[async_trait]
impl GrafanaOps for NoGrafana {
    async fn policy_tree(&self) -> Result<Value> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn put_policy_tree(&self, _: &Value) -> Result<()> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn mute_timings(&self) -> Result<Value> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn upsert_contact_point(&self, _: &ContactPoint) -> Result<String> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn delete_contact_point(&self, _: &str) -> Result<()> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn active_alerts(&self) -> Result<Vec<ActiveAlert>> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn create_silence(&self, _: &Labels, _: i64, _: &str) -> Result<String> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn delete_silence(&self, _: &str) -> Result<()> {
        Err(anyhow!("GRAFANA_URL is not set"))
    }
    async fn annotate(&self, _: i64, _: &str, _: &[&str]) -> Result<()> {
        Ok(())
    }
}
