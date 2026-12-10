//! Keeps every connected computer's incident list current: a snapshot on
//! connect and after every change (P35: the whole list, never a diff).

use super::send::{priority, urgency};
use super::AgentHub;
use crate::db::{self, Incident, IncidentFilter};
use crate::engine::Engine;
use crate::model::Status;
use anyhow::Result;
use lockdown_protocol::{AgentIncident, HubMessage, IncidentStatus};
use std::sync::Arc;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

fn status(s: Status) -> IncidentStatus {
    match s {
        Status::Triggered => IncidentStatus::Triggered,
        Status::Acknowledged => IncidentStatus::Acknowledged,
        Status::Resolved => IncidentStatus::Resolved,
    }
}

fn agent_incident(i: &Incident, person: i64) -> AgentIncident {
    AgentIncident {
        number: i.number,
        title: i.title.clone(),
        service: i.service_name.clone(),
        status: status(i.status()),
        urgency: urgency(i.urgency()),
        priority: priority(i.priority()),
        drill: i.is_drill,
        acked_by_me: i.acknowledged_by == Some(person),
        created_at: i.created_at,
    }
}

async fn open(engine: &Engine) -> Result<Vec<Incident>> {
    let f = IncidentFilter {
        statuses: vec![Status::Triggered, Status::Acknowledged],
        limit: 500,
        ..IncidentFilter::default()
    };
    db::incidents(&engine.db, &f).await
}

/// Every open incident as this person's computer shows it, worst first.
pub fn snapshot_for(open: &[Incident], person: i64) -> HubMessage {
    let mut incidents: Vec<AgentIncident> =
        open.iter().map(|i| agent_incident(i, person)).collect();
    incidents.sort_by_key(|i| i.rank());
    HubMessage::Snapshot { incidents }
}

/// Sends the snapshot to one computer, or to all of them.
pub async fn send_snapshots(engine: &Engine, agents: &AgentHub, only: Option<&str>) {
    let list = match open(engine).await {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("desktop agents: reading open incidents failed: {e:#}");
            return;
        }
    };
    for (device, person) in agents.connected() {
        if only.is_none_or(|d| d == device) {
            agents.send(&device, snapshot_for(&list, person));
        }
    }
}

/// Runs for the life of the hub.
pub async fn follow(engine: Arc<Engine>, agents: Arc<AgentHub>) {
    let mut rx = engine.subscribe();
    loop {
        match rx.recv().await {
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return,
        }
        // One snapshot for a burst of changes.
        while !matches!(
            rx.try_recv(),
            Err(TryRecvError::Empty | TryRecvError::Closed)
        ) {}
        send_snapshots(&engine, &agents, None).await;
    }
}
