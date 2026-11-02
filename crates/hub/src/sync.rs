//! Keeping the hub and Grafana in step: chains → contact points, the
//! ready-made routes → policy tree (first start only), the policy tree →
//! the engine's routes, and reconciliation of active alerts.

use crate::db;
use crate::defaults::builtin_routes;
use crate::engine::Engine;
use crate::grafana::{ContactPoint, GrafanaOps};
use crate::policy::{
    build_lockdown_policy, contact_point_name, contact_point_uid, insert_lockdown_policy,
    parse_routes,
};
use anyhow::Result;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub struct Sync {
    pub engine: Arc<Engine>,
    pub grafana: Arc<dyn GrafanaOps>,
    /// How Grafana reaches the hub, e.g. `http://lockdown-hub:8080`.
    pub hub_url: String,
    pub webhook_secret: String,
}

impl Sync {
    /// Creates or updates the contact point for every chain.
    pub async fn sync_chains(&self) -> Result<()> {
        for c in db::chains(&self.engine.db).await? {
            self.sync_chain(&c).await?;
        }
        Ok(())
    }

    pub async fn sync_chain(&self, c: &crate::routing::Chain) -> Result<()> {
        let cp = ContactPoint {
            uid: contact_point_uid(&c.slug),
            name: contact_point_name(c),
            url: format!("{}/hooks/grafana/{}", self.hub_url, c.slug),
            bearer: self.webhook_secret.clone(),
        };
        let uid = self.grafana.upsert_contact_point(&cp).await?;
        db::mark_chain_synced(&self.engine.db, &c.slug, &uid, self.engine.clock.now()).await?;
        Ok(())
    }

    /// Adds the ready-made routes to Grafana's policy tree once. After that
    /// they're Dylan's to edit, and deleting them is respected.
    pub async fn seed_routes(&self) -> Result<()> {
        if db::get_setting(&self.engine.db, "routes_seeded")
            .await?
            .is_some()
        {
            return Ok(());
        }
        let chains = db::chains(&self.engine.db).await?;
        let mut tree = self.grafana.policy_tree().await?;
        if insert_lockdown_policy(&mut tree, build_lockdown_policy(&builtin_routes(), &chains)) {
            self.grafana.put_policy_tree(&tree).await?;
            tracing::info!("added the Lockdown routes to Grafana's notification policies");
        }
        db::set_setting(&self.engine.db, "routes_seeded", "1").await
    }

    /// Reads the routes from Grafana's policy tree into the engine.
    pub async fn refresh_routes(&self) -> Result<()> {
        let tree = self.grafana.policy_tree().await?;
        let receivers: HashMap<String, String> = db::chains(&self.engine.db)
            .await?
            .iter()
            .map(|c| (contact_point_name(c), c.slug.clone()))
            .collect();
        let routes = parse_routes(&tree, &receivers);
        tracing::debug!(count = routes.len(), "routes read from Grafana");
        self.engine.set_routes(routes);
        Ok(())
    }

    pub async fn reconcile(&self) -> Result<()> {
        let alerts = self.grafana.active_alerts().await?;
        self.engine.reconcile(alerts).await
    }

    /// Startup, then reconciliation every 30 s and a route refresh every minute.
    pub async fn run(self: Arc<Self>) {
        let mut setup_done = false;
        let mut tick: u64 = 0;
        loop {
            if !setup_done {
                match self.setup().await {
                    Ok(()) => setup_done = true,
                    Err(e) => tracing::warn!("Grafana setup: {e:#} (retrying in 30 s)"),
                }
            }
            if setup_done && tick % 2 == 0 {
                if let Err(e) = self.refresh_routes().await {
                    tracing::warn!("reading Grafana's policy tree: {e:#}");
                }
            }
            if let Err(e) = self.reconcile().await {
                tracing::warn!("reconciling with Grafana: {e:#}");
            }
            tick += 1;
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    }

    async fn setup(&self) -> Result<()> {
        self.sync_chains().await?;
        self.seed_routes().await?;
        Ok(())
    }
}
