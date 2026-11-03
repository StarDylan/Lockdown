//! Keeping the hub and Grafana in step: the hub's one contact point, its
//! policy in Grafana's tree (written once), and reconciliation of active
//! alerts.

use crate::db;
use crate::engine::Engine;
use crate::grafana::tree::{
    put_lockdown_policy, CONTACT_POINT_NAME, CONTACT_POINT_UID, OLD_CONTACT_POINTS,
};
use crate::grafana::{ContactPoint, GrafanaOps};
use anyhow::Result;
use std::sync::Arc;
use std::time::Duration;

pub struct Sync {
    pub engine: Arc<Engine>,
    pub grafana: Arc<dyn GrafanaOps>,
    /// How Grafana reaches the hub, e.g. `http://lockdown-hub:8080`.
    pub hub_url: String,
    pub webhook_secret: String,
    /// The last round with Grafana, for the Settings page.
    pub status: std::sync::Mutex<SyncStatus>,
}

#[derive(Debug, Clone, Default)]
pub struct SyncStatus {
    pub last_ok: Option<crate::time::Millis>,
    pub last_error: Option<(crate::time::Millis, String)>,
}

impl Sync {
    /// Creates or updates the contact point Grafana sends alerts to.
    pub async fn sync_contact_point(&self) -> Result<()> {
        let cp = ContactPoint {
            uid: CONTACT_POINT_UID.into(),
            name: CONTACT_POINT_NAME.into(),
            url: format!("{}/hooks/grafana", self.hub_url),
            bearer: self.webhook_secret.clone(),
        };
        self.grafana.upsert_contact_point(&cp).await?;
        Ok(())
    }

    /// Puts the hub's policy in Grafana's tree once (replacing the old
    /// route subtree), then removes the old chains' contact points. After
    /// that the policy is Dylan's to edit, and deleting it is respected.
    pub async fn seed_policy(&self) -> Result<()> {
        if db::get_setting(&self.engine.db, "grafana_policy_v2")
            .await?
            .is_some()
        {
            return Ok(());
        }
        let mut tree = self.grafana.policy_tree().await?;
        if put_lockdown_policy(&mut tree) {
            self.grafana.put_policy_tree(&tree).await?;
            tracing::info!("put the Lockdown policy in Grafana's notification policies");
        }
        for uid in OLD_CONTACT_POINTS {
            if let Err(e) = self.grafana.delete_contact_point(uid).await {
                tracing::debug!("old contact point {uid}: {e:#}");
            }
        }
        db::set_setting(&self.engine.db, "grafana_policy_v2", "1").await
    }

    pub async fn reconcile(&self) -> Result<()> {
        let alerts = self.grafana.active_alerts().await?;
        self.engine.reconcile(alerts).await
    }

    /// Startup, then reconciliation every 30 s.
    pub async fn run(self: Arc<Self>) {
        let mut setup_done = false;
        loop {
            if !setup_done {
                match self.setup().await {
                    Ok(()) => setup_done = true,
                    Err(e) => {
                        tracing::warn!("Grafana setup: {e:#} (retrying in 30 s)");
                        self.record(Some(format!("{e:#}")));
                    }
                }
            }
            match self.reconcile().await {
                Ok(()) if setup_done => self.record(None),
                Ok(()) => {}
                Err(e) => {
                    tracing::warn!("reconciling with Grafana: {e:#}");
                    self.record(Some(format!("{e:#}")));
                }
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    }

    pub fn record(&self, error: Option<String>) {
        let now = self.engine.clock.now();
        let mut s = self.status.lock().unwrap();
        match error {
            None => s.last_ok = Some(now),
            Some(e) => s.last_error = Some((now, e)),
        }
    }

    async fn setup(&self) -> Result<()> {
        self.sync_contact_point().await?;
        self.seed_policy().await?;
        Ok(())
    }
}
