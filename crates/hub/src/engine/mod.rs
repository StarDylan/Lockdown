//! The alarm engine: state machine, escalation timers, deliveries and
//! actions (`docs/alarm-lifecycle.md`, P6).
//!
//! Every change goes through one lock, so webhook calls, reconciliation,
//! timers and actions never interleave. Timers live in the `timers` table
//! and survive restarts.

use crate::agents::AgentRegistry;
use crate::db::{self, AlarmRow, PersonRow};
use crate::escalation::{self, Channel, Policy, DEFAULT_POLICY};
use crate::grafana::{label_key, public_labels, ActiveAlert, GrafanaOps, Labels};
use crate::notify::{Notifier, PushKind, PushMessage};
use crate::presence::{Field, PresenceStore};
use crate::time::{clock_time, human_duration, Clock, Millis, MINUTE};
use anyhow::{anyhow, bail, Context, Result};
use lockdown_protocol::{AgentAlarm, AlarmState, HubMessage, Level};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::{watch, Mutex, Notify};

/// Pushes for an alarm older than this say how long it's been going.
pub const SINCE_AFTER: Millis = 2 * MINUTE;
/// How long an All clear silence lasts if the source never recovers.
pub const ALL_CLEAR_SILENCE: Millis = 30 * 24 * 60 * MINUTE;

#[derive(Debug, Clone)]
pub struct IncomingAlert {
    pub labels: Labels,
    pub annotations: Labels,
    pub fingerprint: Option<String>,
    pub firing: bool,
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
    Ack,
    /// "Mark as triggered".
    Unack,
    Snooze {
        until: Millis,
    },
    EscalateNow,
    AllClear {
        reason: ClearReason,
    },
    Reopen,
    /// Replaces the alarm's one shared note (D57). Empty clears it.
    SetNote {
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

    /// The alarm's escalation policy: by its slug, else Household, else
    /// the built-in Household if even that was deleted from the database.
    pub async fn policy(&self, slug: &str) -> Result<Policy> {
        if let Some(p) = db::policy(&self.db, slug).await? {
            return Ok(p);
        }
        if let Some(p) = db::policy(&self.db, DEFAULT_POLICY).await? {
            return Ok(p);
        }
        Ok(escalation::builtin_policies()
            .into_iter()
            .find(|p| p.slug == DEFAULT_POLICY)
            .expect("household policy exists"))
    }

    /// Records a presence value from Home Assistant (shown on the People
    /// page and published over MQTT; alarms don't depend on it).
    pub async fn presence_changed(
        &self,
        person: &str,
        field: Field,
        value: Option<bool>,
    ) -> Result<()> {
        let _g = self.lock.lock().await;
        if db::person(&self.db, person).await?.is_none() {
            return Ok(());
        }
        if self
            .presence
            .set(&self.db, person, field, value, self.now())
            .await?
        {
            tracing::debug!(person, field = field.as_str(), ?value, "presence changed");
        }
        Ok(())
    }
}

mod actions;
mod agents;
mod alerts;
mod api_alarms;
mod explain;
mod layers;
mod raise;
mod resolve;
mod send;
mod summary;
mod timers;
mod undelivered;

pub use api_alarms::{ApiAlarm, Source};
pub use raise::{RaiseError, RaiseRequest};

pub use explain::ActionKind;
pub use summary::Summary;
