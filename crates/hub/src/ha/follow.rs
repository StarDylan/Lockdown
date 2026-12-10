//! Keeps Home Assistant's entities current: a snapshot of Lockdown after
//! every change, and an incident event for `event.lockdown_incident` when an
//! incident is triggered, acknowledged, escalated or resolved.

use super::proto::{Brief, Out, ServiceState, Snapshot};
use super::HaHub;
use crate::db::{self, Incident, IncidentFilter};
use crate::engine::Engine;
use crate::model::{Status, Urgency};
use anyhow::Result;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

pub fn brief(engine: &Engine, i: &Incident) -> Brief {
    Brief {
        number: i.number,
        title: i.title.clone(),
        service: i.service_name.clone(),
        status: i.status.clone(),
        urgency: i.urgency.clone(),
        priority: i.priority().map(|p| p.label().to_string()),
        drill: i.is_drill,
        url: engine.incident_url(i.number),
    }
}

/// Worst first: high urgency, then the highest priority, then the oldest.
fn rank(i: &Incident) -> (u8, i64, i64) {
    let u = if i.urgency() == Urgency::High { 0 } else { 1 };
    (u, i.priority.unwrap_or(9), i.number)
}

async fn open(engine: &Engine) -> Result<Vec<Incident>> {
    let f = IncidentFilter {
        statuses: vec![Status::Triggered, Status::Acknowledged],
        limit: 500,
        ..IncidentFilter::default()
    };
    db::incidents(&engine.db, &f).await
}

pub async fn snapshot(engine: &Engine) -> Result<Snapshot> {
    let mut open = open(engine).await?;
    open.sort_by_key(rank);
    let triggered: Vec<&Incident> = open
        .iter()
        .filter(|i| i.status() == Status::Triggered)
        .collect();
    let services = db::services(&engine.db)
        .await?
        .into_iter()
        .map(|s| {
            let worst = triggered.iter().find(|i| i.service_id == s.id);
            ServiceState {
                id: s.id,
                name: s.name,
                triggered: worst.is_some(),
                incident: worst.map(|i| i.number),
                urgency: worst.map(|i| i.urgency.clone()),
                priority: worst
                    .and_then(|i| i.priority())
                    .map(|p| p.label().to_string()),
            }
        })
        .collect();
    let worst = triggered.first();
    Ok(Snapshot {
        open: open.len(),
        triggered: triggered.len(),
        acknowledged: open.len() - triggered.len(),
        highest_urgency: match worst {
            None => "none",
            Some(i) => i.urgency().as_str(),
        },
        worst: worst.map(|i| i.number),
        incidents: open.iter().map(|i| brief(engine, i)).collect(),
        services,
    })
}

/// What happened between two looks at an incident, if worth an event.
fn event(before: Option<(Status, i64)>, now: &Incident) -> Option<&'static str> {
    let (s, layer) = (now.status(), now.layer);
    match (before, s) {
        (None, Status::Triggered) => Some("triggered"),
        (None, _) => None,
        (Some(_), Status::Resolved) => Some("resolved"),
        (Some((b, _)), Status::Acknowledged) if b != Status::Acknowledged => Some("acknowledged"),
        (Some((b, _)), Status::Triggered) if b != Status::Triggered => Some("triggered"),
        (Some((_, l)), Status::Triggered) if layer > l => Some("escalated"),
        _ => None,
    }
}

/// Runs for the life of the hub.
pub async fn follow(engine: Arc<Engine>, ha: Arc<HaHub>) {
    let mut rx = engine.subscribe();
    let mut seen: HashMap<i64, (Status, i64)> = HashMap::new();
    match open(&engine).await {
        Ok(list) => seen.extend(list.iter().map(|i| (i.number, (i.status(), i.layer)))),
        Err(e) => tracing::warn!("home assistant: reading open incidents failed: {e:#}"),
    }
    loop {
        let mut changed = BTreeSet::new();
        match rx.recv().await {
            Ok(c) => {
                changed.insert(c.incident);
            }
            Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return,
        }
        loop {
            match rx.try_recv() {
                Ok(c) => {
                    changed.insert(c.incident);
                }
                Err(TryRecvError::Lagged(_)) => {}
                Err(_) => break,
            }
        }
        for n in changed {
            let Ok(Some(i)) = db::incident(&engine.db, n).await else {
                continue;
            };
            if let Some(ev) = event(seen.get(&n).copied(), &i) {
                ha.send(Out::Incident {
                    event: ev,
                    incident: brief(&engine, &i),
                });
            }
            if i.is_open() {
                seen.insert(n, (i.status(), i.layer));
            } else {
                seen.remove(&n);
            }
        }
        if ha.is_connected() {
            match snapshot(&engine).await {
                Ok(s) => {
                    ha.send(Out::Snapshot(s));
                }
                Err(e) => tracing::warn!("home assistant: snapshot failed: {e:#}"),
            }
        }
    }
}
