//! The alarm engine: state machine, escalation timers, deliveries and
//! actions (`docs/alarm-lifecycle.md`, P6).
//!
//! Every change goes through one lock, so webhook calls, reconciliation,
//! timers and actions never interleave. Timers live in the `timers` table
//! and survive restarts.

use crate::agents::AgentRegistry;
use crate::db::{self, AlarmRow, PersonRow};
use crate::defaults::{builtin_routes, RouteDef, StepDef, DEFAULT_ROUTE};
use crate::grafana::{label_key, public_labels, ActiveAlert, GrafanaOps, Labels};
use crate::notify::{Notifier, PushKind, PushMessage};
use crate::presence::{Field, PresenceStore};
use crate::routing::{self, AlarmCtx, Chain, DeviceCtx, Endpoint, Outcome, PersonCtx};
use crate::time::{clock_time, human_duration, Clock, Millis, MINUTE, SECOND};
use anyhow::{anyhow, bail, Context, Result};
use lockdown_protocol::{AgentAlarm, AlarmState, HubMessage, Level};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use tokio::sync::{watch, Mutex, Notify};

/// Presence changes must hold this long before Follow reroutes (safety rule 4).
pub const SETTLE: Millis = 2 * MINUTE;
/// Level 5 repeats at least this often.
pub const EMERGENCY_REPEAT: Millis = MINUTE;
/// How long an All clear silence lasts if the source never recovers.
pub const ALL_CLEAR_SILENCE: Millis = 30 * 24 * 60 * MINUTE;

#[derive(Debug, Clone)]
pub enum Source {
    /// Grafana's webhook, sent to this chain's contact point.
    Webhook { chain: String },
    /// Found in Grafana's active alerts by reconciliation.
    Reconcile,
}

#[derive(Debug, Clone)]
pub struct IncomingAlert {
    pub labels: Labels,
    pub annotations: Labels,
    pub fingerprint: Option<String>,
    pub firing: bool,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClearReason {
    Fixed,
    FalseAlarm,
    PlannedWork,
    Duplicate,
    Other,
}

impl ClearReason {
    pub fn label(self) -> &'static str {
        match self {
            ClearReason::Fixed => "Fixed",
            ClearReason::FalseAlarm => "False alarm",
            ClearReason::PlannedWork => "Planned work",
            ClearReason::Duplicate => "Duplicate",
            ClearReason::Other => "Other",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Ack {
        note: Option<String>,
    },
    /// "Mark as triggered".
    Unack {
        reason: Option<String>,
    },
    Snooze {
        until: Millis,
        note: Option<String>,
    },
    EscalateNow {
        note: Option<String>,
    },
    AllClear {
        reason: ClearReason,
        details: Option<String>,
    },
    Reopen {
        reason: Option<String>,
    },
    Note {
        note: String,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Actor {
    pub person: Option<String>,
    pub device: Option<String>,
    /// Where the action came from, for the timeline: "iPhone", "hub page"...
    pub via: Option<String>,
}

impl Actor {
    pub fn person(id: &str, via: &str) -> Actor {
        Actor {
            person: Some(id.to_string()),
            device: None,
            via: Some(via.to_string()),
        }
    }
}

pub struct EngineConfig {
    /// How people's browsers and phones reach the hub page.
    pub public_url: String,
}

pub struct Engine {
    pub db: SqlitePool,
    pub clock: Arc<dyn Clock>,
    notifier: Arc<dyn Notifier>,
    grafana: Arc<dyn GrafanaOps>,
    pub presence: PresenceStore,
    pub agents: AgentRegistry,
    routes: RwLock<HashMap<String, RouteDef>>,
    timings: RwLock<crate::quiet::Timings>,
    lock: Mutex<()>,
    /// Woken when timers change, so the scheduler re-reads the next due time.
    pub timers_changed: Notify,
    /// Bumped whenever alarm state changes (MQTT, page).
    pub changed: watch::Sender<u64>,
    config: EngineConfig,
}

type TimerTuple = (i64, Option<i64>, String, i64, Option<String>);

struct TimerRow {
    id: i64,
    alarm_id: Option<i64>,
    kind: String,
    step: i64,
    data_json: Option<String>,
}

impl Engine {
    pub async fn new(
        db: SqlitePool,
        clock: Arc<dyn Clock>,
        notifier: Arc<dyn Notifier>,
        grafana: Arc<dyn GrafanaOps>,
        config: EngineConfig,
    ) -> Result<Arc<Engine>> {
        db::seed(&db).await?;
        let presence = PresenceStore::load(&db).await?;
        let (changed, _) = watch::channel(0);
        Ok(Arc::new(Engine {
            db,
            clock,
            notifier,
            grafana,
            presence,
            agents: AgentRegistry::default(),
            routes: RwLock::new(HashMap::new()),
            timings: RwLock::new(HashMap::new()),
            lock: Mutex::new(()),
            timers_changed: Notify::new(),
            changed,
            config,
        }))
    }

    fn now(&self) -> Millis {
        self.clock.now()
    }

    fn bump(&self) {
        self.changed.send_modify(|v| *v += 1);
    }

    // ---------------------------------------------------------------- routes

    /// Replaces the routes read from Grafana's policy tree.
    pub fn set_routes(&self, routes: Vec<RouteDef>) {
        let mut map = self.routes.write().unwrap();
        map.clear();
        for r in routes {
            map.insert(r.name.clone(), r);
        }
    }

    pub fn route(&self, name: &str) -> RouteDef {
        if let Some(chain) = name.strip_prefix("chain:") {
            return RouteDef {
                name: name.to_string(),
                steps: vec![StepDef {
                    chain_slug: chain.to_string(),
                    delay: 0,
                    repeat: 60 * MINUTE,
                    quiet: Default::default(),
                }],
            };
        }
        if let Some(r) = self.routes.read().unwrap().get(name) {
            return r.clone();
        }
        let builtin = builtin_routes();
        builtin
            .iter()
            .find(|r| r.name == name)
            .or_else(|| builtin.iter().find(|r| r.name == DEFAULT_ROUTE))
            .cloned()
            .expect("household route exists")
    }

    fn route_has_chain(&self, route: &str, chain: &str) -> bool {
        self.route(route)
            .steps
            .iter()
            .any(|s| s.chain_slug == chain)
    }

    async fn chain(&self, slug: &str) -> Result<Chain> {
        let rows = db::chains(&self.db).await?;
        rows.into_iter()
            .find(|c| c.slug == slug)
            .or_else(|| {
                crate::defaults::builtin_chains()
                    .into_iter()
                    .find(|c| c.slug == slug)
            })
            .ok_or_else(|| anyhow!("no chain {slug:?}"))
    }

    // ---------------------------------------------------------------- people

    async fn people_ctx(&self) -> Result<(Vec<PersonRow>, Vec<PersonCtx>)> {
        let people = db::people(&self.db).await?;
        let devices: Vec<(String, String)> = sqlx::query_as("SELECT id, person_id FROM devices")
            .fetch_all(&self.db)
            .await?;
        let ctx = people
            .iter()
            .map(|p| PersonCtx {
                id: p.id.clone(),
                roles: p.role_list(),
                has_phone: p.ha_notify_service.is_some(),
                presence: self.presence.get(&p.id),
                devices: devices
                    .iter()
                    .filter(|(_, owner)| owner == &p.id)
                    .map(|(id, _)| {
                        let live = self.agents.presence(id);
                        DeviceCtx {
                            id: id.clone(),
                            online: live.is_some(),
                            in_use: live.map(|l| l.in_use).unwrap_or(false),
                        }
                    })
                    .collect(),
            })
            .collect();
        Ok((people, ctx))
    }

    /// Who a chain would reach right now for an alarm like this (the chain
    /// builder's live preview, and every delivery).
    pub async fn preview(&self, chain: &Chain, alarm: &AlarmCtx) -> Result<routing::Resolution> {
        let (_, ctx) = self.people_ctx().await?;
        Ok(routing::resolve(chain, alarm, &ctx))
    }
}

mod actions;
mod agents;
mod alerts;
mod explain;
mod follow;
mod quiet;
mod resolve;
mod send;
mod steps;
mod timers;

pub use explain::ActionKind;
pub use follow::Summary;
