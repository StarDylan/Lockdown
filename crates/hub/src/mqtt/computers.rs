//! Publishes each desktop computer's entities and state whenever a
//! computer connects, disconnects, reports something, is linked or is
//! revoked (D48). A revoked computer's entities are removed from HA.

use super::discovery::{computer_discovery, computer_payload, computer_topic};
use crate::db;
use crate::engine::Engine;
use anyhow::Result;
use rumqttc::{AsyncClient, QoS};
use std::collections::HashSet;
use std::sync::Arc;

async fn publish(client: &AsyncClient, engine: &Engine, known: &mut HashSet<String>) -> Result<()> {
    let devices = db::devices(&engine.db).await?;
    let now: HashSet<String> = devices.iter().map(|d| d.id.clone()).collect();
    for d in &devices {
        for (topic, cfg) in computer_discovery(d) {
            client
                .publish(topic, QoS::AtLeastOnce, true, cfg.to_string())
                .await?;
        }
        let live = engine.agents.state(&d.id);
        client
            .publish(
                computer_topic(&d.id),
                QoS::AtLeastOnce,
                true,
                computer_payload(live.as_ref()).to_string(),
            )
            .await?;
    }
    for gone in known.difference(&now) {
        // An empty retained config removes the entity from HA.
        let stub = db::DeviceRow {
            id: gone.clone(),
            ..Default::default()
        };
        for (topic, _) in computer_discovery(&stub) {
            client.publish(topic, QoS::AtLeastOnce, true, "").await?;
        }
        client
            .publish(computer_topic(gone), QoS::AtLeastOnce, true, "")
            .await?;
    }
    *known = now;
    Ok(())
}

/// Runs for as long as the hub does. Bump `engine.agents.changed` to
/// republish everything (e.g. after reconnecting to the broker).
pub async fn run(client: AsyncClient, engine: Arc<Engine>) {
    let mut changed = engine.agents.changed.subscribe();
    let mut known = HashSet::new();
    loop {
        if let Err(e) = publish(&client, &engine, &mut known).await {
            tracing::debug!("mqtt computers: {e:#}");
        }
        if changed.changed().await.is_err() {
            return;
        }
    }
}
