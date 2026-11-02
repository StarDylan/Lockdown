//! The alarm engine: state machine, escalation timers, deliveries and
//! actions (`docs/alarm-lifecycle.md`, P6).
//!
//! Every change goes through one lock, so webhook calls, reconciliation,
//! timers and actions never interleave. Timers live in the `timers` table
//! and survive restarts.

use crate::db::{self, AlarmRow, PersonRow};
use crate::defaults::{builtin_routes, RouteDef, StepDef, DEFAULT_ROUTE};
use crate::grafana::{label_key, public_labels, ActiveAlert, GrafanaOps, Labels};
use crate::notify::{AgentRegistry, Notifier, PushKind, PushMessage};
use crate::presence::{Field, PresenceStore};
use crate::routing::{self, AlarmCtx, Chain, DeviceCtx, Endpoint, Outcome, PersonCtx};
use crate::time::{clock_time, human_duration, Clock, Millis, MINUTE, SECOND};
use anyhow::{anyhow, bail, Context, Result};
use lockdown_protocol::{AgentAlarm, AlarmState, Level};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use tokio::sync::{watch, Mutex, Notify};

/// Presence changes must hold this long before Follow reroutes (safety rule 4).
pub const SETTLE: Millis = 2 * MINUTE;
/// Level 4 repeats at least this often.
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

    // ---------------------------------------------------------------- events

    async fn event(
        &self,
        alarm_id: i64,
        actor: &Actor,
        action: &str,
        reason: Option<&str>,
        note: Option<&str>,
        data: serde_json::Value,
    ) -> Result<()> {
        let data = if let Some(via) = &actor.via {
            let mut d = data;
            if let Some(o) = d.as_object_mut() {
                o.insert("via".into(), json!(via));
            } else {
                d = json!({ "via": via });
            }
            d
        } else {
            data
        };
        sqlx::query(
            "INSERT INTO alarm_events (alarm_id, at, actor_person_id, device_id, action, reason, note, data_json)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(alarm_id)
        .bind(self.now())
        .bind(&actor.person)
        .bind(&actor.device)
        .bind(action)
        .bind(reason)
        .bind(note.filter(|n| !n.trim().is_empty()))
        .bind(if data.is_null() { None } else { Some(data.to_string()) })
        .execute(&self.db)
        .await?;
        Ok(())
    }

    fn annotate(&self, text: String, tags: Vec<&'static str>) {
        let grafana = self.grafana.clone();
        let at = self.now();
        tokio::spawn(async move {
            if let Err(e) = grafana.annotate(at, &text, &tags).await {
                tracing::debug!("annotation failed: {e:#}");
            }
        });
    }

    // ---------------------------------------------------------------- timers

    async fn schedule(
        &self,
        alarm_id: Option<i64>,
        kind: &str,
        step: i64,
        due_at: Millis,
        data: Option<serde_json::Value>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO timers (alarm_id, kind, step, due_at, data_json) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(alarm_id)
        .bind(kind)
        .bind(step)
        .bind(due_at)
        .bind(data.map(|d| d.to_string()))
        .execute(&self.db)
        .await?;
        self.timers_changed.notify_one();
        Ok(())
    }

    async fn cancel(&self, alarm_id: i64, kinds: &[&str]) -> Result<()> {
        for k in kinds {
            sqlx::query("DELETE FROM timers WHERE alarm_id = ? AND kind = ?")
                .bind(alarm_id)
                .bind(k)
                .execute(&self.db)
                .await?;
        }
        Ok(())
    }

    async fn cancel_all(&self, alarm_id: i64) -> Result<()> {
        sqlx::query("DELETE FROM timers WHERE alarm_id = ?")
            .bind(alarm_id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The next due time, if any.
    pub async fn next_due(&self) -> Result<Option<Millis>> {
        Ok(sqlx::query_scalar("SELECT MIN(due_at) FROM timers")
            .fetch_one(&self.db)
            .await?)
    }

    /// Runs every timer that is due. Returns the next due time.
    pub async fn run_due(&self) -> Result<Option<Millis>> {
        loop {
            let _g = self.lock.lock().await;
            let row: Option<TimerTuple> = sqlx::query_as(
                "SELECT id, alarm_id, kind, step, data_json FROM timers
                 WHERE due_at <= ? ORDER BY due_at, id LIMIT 1",
            )
            .bind(self.now())
            .fetch_optional(&self.db)
            .await?;
            let Some((id, alarm_id, kind, step, data_json)) = row else {
                break;
            };
            sqlx::query("DELETE FROM timers WHERE id = ?")
                .bind(id)
                .execute(&self.db)
                .await?;
            let t = TimerRow {
                id,
                alarm_id,
                kind,
                step,
                data_json,
            };
            if let Err(e) = self.fire_timer(&t).await {
                tracing::error!(timer = t.id, kind = %t.kind, "timer failed: {e:#}");
            }
            drop(_g);
            self.bump();
        }
        self.next_due().await
    }

    async fn fire_timer(&self, t: &TimerRow) -> Result<()> {
        if t.kind == "follow" {
            let d: serde_json::Value =
                serde_json::from_str(t.data_json.as_deref().unwrap_or("{}"))?;
            let person = d["person"].as_str().unwrap_or_default();
            let field = Field::parse(d["field"].as_str().unwrap_or_default());
            let value = d["value"].as_bool();
            // Only if the change held for the whole settle time.
            if let Some(f) = field {
                if self.presence.value(person, f) != value {
                    return Ok(());
                }
            }
            return self.follow_all().await;
        }
        let Some(alarm_id) = t.alarm_id else {
            return Ok(());
        };
        let Some(a) = db::alarm(&self.db, alarm_id).await? else {
            return Ok(());
        };
        if !a.is_active() {
            return Ok(());
        }
        match t.kind.as_str() {
            "step" => {
                if a.state() == AlarmState::Triggered && !a.held {
                    self.run_step(&a, t.step as usize).await?;
                }
            }
            "repeat" => self.repeat(&a).await?,
            "snooze_end" => {
                if a.state() == AlarmState::Acknowledged {
                    self.unack(&a, &Actor::default(), Some("Snooze ended"), "snooze_end")
                        .await?;
                }
            }
            "ack_timeout" => {
                if a.state() == AlarmState::Acknowledged {
                    self.unack(&a, &Actor::default(), Some("Ack timed out"), "ack_timeout")
                        .await?;
                }
            }
            other => tracing::warn!("unknown timer kind {other}"),
        }
        Ok(())
    }

    // ---------------------------------------------------------------- alerts

    async fn find_by_key(&self, key: &str) -> Result<Option<AlarmRow>> {
        Ok(sqlx::query_as(&format!(
            "SELECT {} FROM alarms WHERE label_key = ? AND (state != 'resolved' OR source_firing = 1)
             ORDER BY id DESC LIMIT 1",
            db::ALARM_COLS
        ))
        .bind(key)
        .fetch_optional(&self.db)
        .await?)
    }

    /// A Grafana alert fired or resolved. Returns the alarm id it maps to.
    pub async fn alert(&self, a: IncomingAlert) -> Result<Option<i64>> {
        let id = {
            let _g = self.lock.lock().await;
            self.alert_locked(a).await?
        };
        self.bump();
        Ok(id)
    }

    async fn alert_locked(&self, a: IncomingAlert) -> Result<Option<i64>> {
        let key = label_key(&a.labels);
        let existing = self.find_by_key(&key).await?;

        if !a.firing {
            let Some(alarm) = existing else {
                return Ok(None);
            };
            self.source_recovered(&alarm).await?;
            return Ok(Some(alarm.id));
        }

        if let Some(alarm) = existing {
            if alarm.is_active() {
                if let Source::Webhook { chain } = &a.source {
                    self.backstop(&alarm, chain).await?;
                }
            }
            // A resolved alarm whose source still fires (All clear, or an
            // acked event) stays resolved.
            return Ok(Some(alarm.id));
        }

        let chain = match &a.source {
            Source::Webhook { chain } => Some(chain.clone()),
            Source::Reconcile => None,
        };
        let id = self.create_alarm(&a, &key, chain.as_deref(), false).await?;
        Ok(Some(id))
    }

    async fn create_alarm(
        &self,
        a: &IncomingAlert,
        key: &str,
        via_chain: Option<&str>,
        is_drill: bool,
    ) -> Result<i64> {
        let now = self.now();
        let labels = public_labels(&a.labels);
        let level: Level = labels
            .get("severity")
            .and_then(|s| s.parse().ok())
            .unwrap_or(Level::Warning);
        let alertname = labels
            .get("alertname")
            .cloned()
            .unwrap_or_else(|| "Alarm".into());
        let title = a
            .annotations
            .get("summary")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| alertname.clone());
        let mut route = labels
            .get("route")
            .filter(|r| !r.is_empty())
            .cloned()
            .unwrap_or_else(|| DEFAULT_ROUTE.to_string());
        // A chain's contact point used outside the Lockdown routes: just that chain.
        if let Some(c) = via_chain {
            if !labels.contains_key("route") && !self.route_has_chain(&route, c) {
                route = format!("chain:{c}");
            }
        }
        let kind = match labels.get("kind").map(String::as_str) {
            Some("event") => "event",
            _ => "condition",
        };
        let depends = labels.get("depends").cloned();
        let held = match &depends {
            Some(parent) => {
                let n: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM alarms WHERE alertname = ? AND state != 'resolved'",
                )
                .bind(parent)
                .fetch_one(&self.db)
                .await?;
                n > 0
            }
            None => false,
        };

        let id: i64 = sqlx::query_scalar(
            "INSERT INTO alarms (label_key, grafana_fingerprint, alertname, title, labels_json,
                annotations_json, level, original_level, route, kind, person, backup, depends,
                state, held, is_drill, source_firing, fired_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'triggered', ?, ?, ?, ?) RETURNING id",
        )
        .bind(key)
        .bind(&a.fingerprint)
        .bind(&alertname)
        .bind(&title)
        .bind(serde_json::to_string(&labels)?)
        .bind(serde_json::to_string(&a.annotations)?)
        .bind(level.number())
        .bind(level.number())
        .bind(&route)
        .bind(kind)
        .bind(labels.get("person"))
        .bind(labels.get("backup"))
        .bind(&depends)
        .bind(held)
        .bind(is_drill)
        .bind(!is_drill)
        .bind(now)
        .fetch_one(&self.db)
        .await?;

        let note = held.then(|| {
            format!(
                "Quiet while {} is active",
                depends.clone().unwrap_or_default()
            )
        });
        self.event(
            id,
            &Actor::default(),
            "triggered",
            None,
            note.as_deref(),
            json!({ "level": level.number(), "route": route, "drill": is_drill }),
        )
        .await?;
        tracing::info!(alarm = id, %alertname, %level, %route, drill = is_drill, "alarm triggered");
        if !is_drill {
            self.annotate(
                format!("Lockdown: {title} triggered ({level})"),
                vec!["lockdown", "triggered"],
            );
        }

        if !held {
            let alarm = db::alarm(&self.db, id).await?.context("alarm vanished")?;
            self.start_escalation(&alarm).await?;
        }
        Ok(id)
    }

    /// Runs step 1 now and schedules the rest.
    async fn start_escalation(&self, alarm: &AlarmRow) -> Result<()> {
        // Level 0 is recorded and listed, never delivered.
        if alarm.level() == Level::Info {
            return Ok(());
        }
        let route = self.route(&alarm.route);
        let base = route.steps.first().map(|s| s.delay).unwrap_or(0);
        let now = self.now();
        for (i, s) in route.steps.iter().enumerate().skip(1) {
            self.schedule(
                Some(alarm.id),
                "step",
                i as i64 + 1,
                now + (s.delay - base).max(0),
                None,
            )
            .await?;
        }
        self.run_step(alarm, 1).await
    }

    /// If Grafana's webhook for a later step arrives while the hub hasn't
    /// run it (a lost timer), run it now.
    async fn backstop(&self, alarm: &AlarmRow, chain: &str) -> Result<()> {
        if alarm.state() != AlarmState::Triggered || alarm.held {
            return Ok(());
        }
        let route = self.route(&alarm.route);
        let base = route.steps.first().map(|s| s.delay).unwrap_or(0);
        let now = self.now();
        let due = route.steps.iter().enumerate().find(|(i, s)| {
            (*i as i64 + 1) > alarm.current_step
                && s.chain_slug == chain
                && now + 30 * SECOND >= alarm.fired_at + (s.delay - base)
        });
        if let Some((i, _)) = due {
            let step = i as i64 + 1;
            tracing::warn!(
                alarm = alarm.id,
                step,
                "running step from Grafana's webhook (backstop)"
            );
            sqlx::query("DELETE FROM timers WHERE alarm_id = ? AND kind = 'step' AND step <= ?")
                .bind(alarm.id)
                .bind(step)
                .execute(&self.db)
                .await?;
            self.run_step(alarm, step as usize).await?;
        }
        Ok(())
    }

    async fn run_step(&self, alarm: &AlarmRow, step: usize) -> Result<()> {
        let route = self.route(&alarm.route);
        let Some(def) = route.steps.get(step - 1) else {
            return Ok(());
        };
        let chain = self.chain(&def.chain_slug).await?;
        sqlx::query("UPDATE alarms SET current_step = ? WHERE id = ?")
            .bind(step as i64)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;

        // A step can raise the level.
        let settings = db::route_settings(&self.db, &alarm.route).await?;
        if let Some(&raise) = settings.raises.get(&step) {
            if i64::from(raise) > alarm.level {
                sqlx::query("UPDATE alarms SET level = ? WHERE id = ?")
                    .bind(i64::from(raise))
                    .bind(alarm.id)
                    .execute(&self.db)
                    .await?;
                let to = Level::from_number(raise.into()).unwrap_or(Level::Emergency);
                self.event(
                    alarm.id,
                    &Actor::default(),
                    "raise",
                    None,
                    None,
                    json!({ "from": alarm.level, "to": raise, "step": step, "text": format!("Raised to {to}") }),
                )
                .await?;
            }
        }
        let mut alarm = db::alarm(&self.db, alarm.id)
            .await?
            .context("alarm vanished")?;

        let mut repeat = def.repeat;
        if alarm.level() >= Level::Emergency {
            repeat = repeat.min(EMERGENCY_REPEAT);
        }
        sqlx::query("UPDATE alarms SET repeat_interval_ms = ? WHERE id = ?")
            .bind(repeat)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        alarm.repeat_interval_ms = Some(repeat);

        let (resolution, sent) = self.deliver_chain(&alarm, &chain, step).await?;
        let names = self.names(&resolution.people()).await?;
        let waiting = resolution.outcome == Outcome::Waiting;
        sqlx::query("UPDATE alarms SET waiting = ? WHERE id = ?")
            .bind(waiting)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        self.event(
            alarm.id,
            &Actor::default(),
            "step",
            None,
            None,
            json!({
                "step": step,
                "chain": chain.slug,
                "chain_name": chain.name,
                "people": names,
                "new": sent,
                "outcome": resolution.outcome,
                "text": step_text(step, &chain.name, &names, &resolution.outcome),
            }),
        )
        .await?;
        Ok(())
    }

    async fn names(&self, ids: &[String]) -> Result<Vec<String>> {
        let people = db::people(&self.db).await?;
        Ok(ids
            .iter()
            .map(|id| {
                people
                    .iter()
                    .find(|p| &p.id == id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| id.clone())
            })
            .collect())
    }

    /// Resolves the chain and sends to every endpoint not already alerted
    /// at this level. Returns the resolution and how many were sent.
    async fn deliver_chain(
        &self,
        alarm: &AlarmRow,
        chain: &Chain,
        step: usize,
    ) -> Result<(routing::Resolution, usize)> {
        let (people, ctx) = self.people_ctx().await?;
        let actx = AlarmCtx {
            level: alarm.level(),
            person: alarm.person.clone(),
            backup: alarm.backup.clone(),
        };
        let resolution = routing::resolve(chain, &actx, &ctx);

        let already: Vec<(String, Option<String>, i64)> = sqlx::query_as(
            "SELECT person_id, device_id, MAX(level) FROM deliveries
             WHERE alarm_id = ? AND kind IN ('push', 'desktop') AND outcome = 'sent'
             GROUP BY person_id, device_id",
        )
        .bind(alarm.id)
        .fetch_all(&self.db)
        .await?;
        let mut sent = 0;
        for ep in &resolution.endpoints {
            let (person, device) = match ep {
                Endpoint::Phone { person } => (person, None),
                Endpoint::Desktop { person, device } => (person, Some(device.clone())),
            };
            let done = already
                .iter()
                .any(|(p, d, lvl)| p == person && d == &device && *lvl >= alarm.level);
            if done {
                continue;
            }
            let Some(row) = people.iter().find(|p| &p.id == person) else {
                continue;
            };
            self.send(alarm, row, ep, step as i64, PushKind::Alert)
                .await?;
            sent += 1;
        }
        if sent > 0 {
            self.ensure_repeat(alarm).await?;
        }
        Ok((resolution, sent))
    }

    async fn ensure_repeat(&self, alarm: &AlarmRow) -> Result<()> {
        let Some(interval) = alarm.repeat_interval_ms.filter(|i| *i > 0) else {
            return Ok(());
        };
        let due = self.now() + interval;
        let existing: Option<Millis> = sqlx::query_scalar(
            "SELECT MIN(due_at) FROM timers WHERE alarm_id = ? AND kind = 'repeat'",
        )
        .bind(alarm.id)
        .fetch_one(&self.db)
        .await?;
        match existing {
            None => {
                self.schedule(Some(alarm.id), "repeat", 0, due, None)
                    .await?
            }
            // A raise can make repeats more frequent: pull the next one in.
            Some(at) if at > due => {
                self.cancel(alarm.id, &["repeat"]).await?;
                self.schedule(Some(alarm.id), "repeat", 0, due, None)
                    .await?;
            }
            Some(_) => {}
        }
        Ok(())
    }

    fn push_text(&self, alarm: &AlarmRow, kind: &PushKind) -> (String, String) {
        let level = alarm.level();
        let drill = if alarm.is_drill { "DRILL · " } else { "" };
        let title = match (kind, level) {
            (PushKind::AllClear, _) => format!("{drill}All clear · {}", alarm.title),
            (_, Level::Emergency) => format!("{drill}CODE RED · {}", alarm.title),
            _ => format!("{drill}{}", alarm.title),
        };
        let ann: Labels = serde_json::from_str(&alarm.annotations_json).unwrap_or_default();
        let detail = ann
            .get("description")
            .filter(|d| !d.is_empty())
            .cloned()
            .unwrap_or_else(|| level.to_string());
        let now = self.now();
        let message = match kind {
            PushKind::AllClear => format!("Resolved at {}", clock_time(now)),
            _ if now - alarm.fired_at > SETTLE => format!(
                "{detail} · since {} ({} ago)",
                clock_time(alarm.fired_at),
                human_duration(now - alarm.fired_at)
            ),
            _ => format!("{detail} · {}", clock_time(alarm.fired_at)),
        };
        (title, message)
    }

    async fn send(
        &self,
        alarm: &AlarmRow,
        person: &PersonRow,
        ep: &Endpoint,
        step: i64,
        kind: PushKind,
    ) -> Result<()> {
        let (channel, device, result, dkind) = match ep {
            Endpoint::Phone { .. } => {
                let Some(service) = &person.ha_notify_service else {
                    return Ok(());
                };
                let (title, message) = self.push_text(alarm, &kind);
                let msg = PushMessage {
                    notify_service: service.clone(),
                    person_id: person.id.clone(),
                    alarm_id: alarm.id,
                    level: alarm.level(),
                    kind: kind.clone(),
                    title,
                    message,
                    url: format!("{}/alarms/{}", self.config.public_url, alarm.id),
                    is_drill: alarm.is_drill,
                };
                let dkind = match kind {
                    PushKind::Alert => "push",
                    PushKind::Repeat => "repeat",
                    PushKind::AllClear => "all_clear",
                };
                ("phone", None, self.notifier.push(&msg).await, dkind)
            }
            Endpoint::Desktop { device, .. } => {
                let a = self.agent_alarm(alarm, &person.id).await?;
                (
                    "desktop",
                    Some(device.clone()),
                    self.notifier.desktop_alert(device, &a).await,
                    "desktop",
                )
            }
        };
        let (outcome, error) = match &result {
            Ok(()) => ("sent", None),
            Err(e) => {
                tracing::warn!(alarm = alarm.id, person = %person.id, "delivery failed: {e:#}");
                ("failed", Some(format!("{e:#}")))
            }
        };
        sqlx::query(
            "INSERT INTO deliveries (alarm_id, person_id, device_id, channel, step, level, kind, sent_at, outcome, error)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(alarm.id)
        .bind(&person.id)
        .bind(device)
        .bind(channel)
        .bind(step)
        .bind(alarm.level)
        .bind(dkind)
        .bind(self.now())
        .bind(outcome)
        .bind(error)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    async fn agent_alarm(&self, alarm: &AlarmRow, person: &str) -> Result<AgentAlarm> {
        let acked: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM alarm_acks WHERE alarm_id = ? AND person_id = ?",
        )
        .bind(alarm.id)
        .bind(person)
        .fetch_one(&self.db)
        .await?;
        Ok(AgentAlarm {
            id: alarm.id,
            title: alarm.title.clone(),
            level: alarm.level(),
            state: alarm.state(),
            is_drill: alarm.is_drill,
            acked_by_me: acked > 0,
            fired_at: alarm.fired_at,
        })
    }

    /// People who were alerted and haven't acked.
    async fn unacked_recipients(&self, alarm_id: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT d.person_id FROM deliveries d
             WHERE d.alarm_id = ? AND d.kind IN ('push', 'desktop')
               AND NOT EXISTS (SELECT 1 FROM alarm_acks k WHERE k.alarm_id = d.alarm_id AND k.person_id = d.person_id)
             ORDER BY d.person_id",
        )
        .bind(alarm_id)
        .fetch_all(&self.db)
        .await?)
    }

    async fn notified(&self, alarm_id: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT person_id FROM deliveries WHERE alarm_id = ? AND kind IN ('push', 'desktop')
             ORDER BY person_id",
        )
        .bind(alarm_id)
        .fetch_all(&self.db)
        .await?)
    }

    async fn repeat(&self, alarm: &AlarmRow) -> Result<()> {
        let recipients = self.unacked_recipients(alarm.id).await?;
        if recipients.is_empty() {
            return Ok(());
        }
        let people = db::people(&self.db).await?;
        for id in &recipients {
            if let Some(p) = people.iter().find(|p| &p.id == id) {
                let ep = Endpoint::Phone { person: id.clone() };
                self.send(alarm, p, &ep, alarm.current_step, PushKind::Repeat)
                    .await?;
            }
        }
        if let Some(interval) = alarm.repeat_interval_ms.filter(|i| *i > 0) {
            self.schedule(Some(alarm.id), "repeat", 0, self.now() + interval, None)
                .await?;
        }
        Ok(())
    }

    /// Grafana says the source recovered.
    async fn source_recovered(&self, alarm: &AlarmRow) -> Result<()> {
        if alarm.is_active() {
            if alarm.is_drill {
                return Ok(());
            }
            self.resolve(alarm, "grafana", &Actor::default(), None, None)
                .await?;
            return Ok(());
        }
        // Resolved by All clear or an acked event; the source has now recovered.
        sqlx::query("UPDATE alarms SET source_firing = 0 WHERE id = ?")
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        let mut text = "Grafana resolved.".to_string();
        if let Some(sid) = &alarm.silence_id {
            match self.grafana.delete_silence(sid).await {
                Ok(()) => text.push_str(" Silence removed."),
                Err(e) => tracing::warn!("couldn't remove silence {sid}: {e:#}"),
            }
            sqlx::query("UPDATE alarms SET silence_id = NULL WHERE id = ?")
                .bind(alarm.id)
                .execute(&self.db)
                .await?;
        }
        self.event(
            alarm.id,
            &Actor::default(),
            "resolved",
            None,
            None,
            json!({ "text": text }),
        )
        .await
    }

    async fn resolve(
        &self,
        alarm: &AlarmRow,
        by: &str,
        actor: &Actor,
        reason: Option<&str>,
        note: Option<&str>,
    ) -> Result<()> {
        let now = self.now();
        let source_firing = by != "grafana" && !alarm.is_drill;
        sqlx::query(
            "UPDATE alarms SET state = 'resolved', resolved_at = ?, resolved_by = ?, source_firing = ?,
                waiting = 0 WHERE id = ?",
        )
        .bind(now)
        .bind(by)
        .bind(source_firing)
        .bind(alarm.id)
        .execute(&self.db)
        .await?;
        self.cancel_all(alarm.id).await?;
        let action = match by {
            "all_clear" => "all_clear",
            _ => "resolved",
        };
        let text = match by {
            "grafana" => "Grafana resolved.".to_string(),
            "event_ack" => "Ended by acknowledgement (event).".to_string(),
            _ => format!("All clear, {}.", reason.unwrap_or("Other")),
        };
        self.event(
            alarm.id,
            actor,
            action,
            reason,
            note,
            json!({ "text": text, "by": by }),
        )
        .await?;
        tracing::info!(alarm = alarm.id, by, "alarm resolved");
        if !alarm.is_drill {
            self.annotate(
                format!("Lockdown: {} resolved", alarm.title),
                vec!["lockdown", "resolved"],
            );
        }

        // "All clear" push to everyone who was alerted.
        let resolved = db::alarm(&self.db, alarm.id)
            .await?
            .context("alarm vanished")?;
        let people = db::people(&self.db).await?;
        for id in self.notified(alarm.id).await? {
            if let Some(p) = people.iter().find(|p| p.id == id) {
                let ep = Endpoint::Phone { person: id.clone() };
                self.send(&resolved, p, &ep, resolved.current_step, PushKind::AllClear)
                    .await?;
            }
        }

        // Alarms that depend on this one may now speak up.
        self.release_children(&alarm.alertname).await
    }

    async fn release_children(&self, parent: &str) -> Result<()> {
        let still: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM alarms WHERE alertname = ? AND state != 'resolved'",
        )
        .bind(parent)
        .fetch_one(&self.db)
        .await?;
        if still > 0 {
            return Ok(());
        }
        let held: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM alarms WHERE depends = ? AND held = 1 AND state != 'resolved'",
        )
        .bind(parent)
        .fetch_all(&self.db)
        .await?;
        for id in held {
            sqlx::query("UPDATE alarms SET held = 0 WHERE id = ?")
                .bind(id)
                .execute(&self.db)
                .await?;
            self.event(
                id,
                &Actor::default(),
                "rerouted",
                None,
                None,
                json!({ "text": format!("{parent} resolved, so this alarm now notifies") }),
            )
            .await?;
            let a = db::alarm(&self.db, id).await?.context("alarm vanished")?;
            if a.state() == AlarmState::Triggered {
                self.start_escalation(&a).await?;
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- reconciliation

    /// Compares Grafana's active alerts with the hub's alarms: creates any
    /// the hub missed, and resolves any Grafana no longer has.
    pub async fn reconcile(&self, alerts: Vec<ActiveAlert>) -> Result<()> {
        {
            let _g = self.lock.lock().await;
            let lockdown: Vec<&ActiveAlert> = alerts
                .iter()
                .filter(|a| {
                    a.labels
                        .get("severity")
                        .is_some_and(|s| s.parse::<Level>().is_ok())
                })
                .collect();
            let keys: HashSet<String> = lockdown.iter().map(|a| label_key(&a.labels)).collect();

            for a in &lockdown {
                let level: Level = a.labels["severity"].parse().unwrap_or(Level::Warning);
                // Respect silences (including All clear's). Quiet hours hold
                // back everything below Level 4 (safety rule 1).
                if a.status.silenced() || (a.status.muted() && level < Level::Emergency) {
                    continue;
                }
                let key = label_key(&a.labels);
                if self.find_by_key(&key).await?.is_none() {
                    tracing::info!(alertname = ?a.labels.get("alertname"), "reconciliation found a missed alert");
                    self.alert_locked(IncomingAlert {
                        labels: a.labels.clone(),
                        annotations: a.annotations.clone(),
                        fingerprint: a.fingerprint.clone(),
                        firing: true,
                        source: Source::Reconcile,
                    })
                    .await?;
                }
            }

            let tracked: Vec<AlarmRow> = sqlx::query_as(&format!(
                "SELECT {} FROM alarms WHERE is_drill = 0 AND (state != 'resolved' OR source_firing = 1)",
                db::ALARM_COLS
            ))
            .fetch_all(&self.db)
            .await?;
            for alarm in tracked {
                let is_lockdown = alarm
                    .labels()
                    .get("severity")
                    .is_some_and(|s| s.parse::<Level>().is_ok());
                if is_lockdown && !keys.contains(&alarm.label_key) {
                    tracing::info!(alarm = alarm.id, "no longer firing in Grafana");
                    self.source_recovered(&alarm).await?;
                }
            }
        }
        self.bump();
        Ok(())
    }

    // ---------------------------------------------------------------- drills

    pub async fn drill(&self, level: Level, route: Option<&str>, by: &Actor) -> Result<i64> {
        let id = {
            let _g = self.lock.lock().await;
            let mut labels = Labels::new();
            labels.insert("alertname".into(), "Test alarm".into());
            labels.insert("severity".into(), level.label().into());
            labels.insert("route".into(), route.unwrap_or(DEFAULT_ROUTE).into());
            labels.insert("lockdown_drill".into(), db::random_token()[..8].to_string());
            let mut annotations = Labels::new();
            annotations.insert("summary".into(), "Test alarm".into());
            annotations.insert("description".into(), format!("Drill at {level}"));
            let a = IncomingAlert {
                labels,
                annotations,
                fingerprint: None,
                firing: true,
                source: Source::Reconcile,
            };
            let key = label_key(&a.labels);
            let id = self.create_alarm(&a, &key, None, true).await?;
            self.event(
                id,
                by,
                "note",
                None,
                Some("Drill started"),
                json!({ "drill": true }),
            )
            .await?;
            id
        };
        self.bump();
        Ok(id)
    }

    // ---------------------------------------------------------------- actions

    /// Runs a person's action on an alarm (`alarm-lifecycle.md` § Actions).
    pub async fn act(&self, alarm_id: i64, action: Action, actor: &Actor) -> Result<()> {
        {
            let _g = self.lock.lock().await;
            let alarm = db::alarm(&self.db, alarm_id)
                .await?
                .ok_or_else(|| anyhow!("no alarm {alarm_id}"))?;
            self.act_locked(&alarm, action, actor).await?;
        }
        self.bump();
        Ok(())
    }

    async fn act_locked(&self, alarm: &AlarmRow, action: Action, actor: &Actor) -> Result<()> {
        let state = alarm.state();
        match action {
            Action::Ack { note } => {
                let person = actor
                    .person
                    .as_deref()
                    .ok_or_else(|| anyhow!("acknowledging needs a person"))?;
                if state == AlarmState::Resolved {
                    bail!("this alarm is already resolved");
                }
                self.ack(alarm, person, actor, note.as_deref()).await
            }
            Action::Unack { reason } => {
                if state != AlarmState::Acknowledged {
                    bail!("only an acknowledged alarm can be marked as triggered");
                }
                self.unack(alarm, actor, reason.as_deref(), "unack").await
            }
            Action::Snooze { until, note } => {
                if state != AlarmState::Acknowledged {
                    bail!("only an acknowledged alarm can be snoozed");
                }
                if until <= self.now() {
                    bail!("snooze must end in the future");
                }
                self.cancel(alarm.id, &["snooze_end", "ack_timeout"])
                    .await?;
                self.schedule(Some(alarm.id), "snooze_end", 0, until, None)
                    .await?;
                self.event(
                    alarm.id,
                    actor,
                    "snooze",
                    None,
                    note.as_deref(),
                    json!({ "until": until, "text": format!("Snoozed until {}", clock_time(until)) }),
                )
                .await
            }
            Action::EscalateNow { note } => {
                if state == AlarmState::Resolved {
                    bail!("this alarm is already resolved");
                }
                let route = self.route(&alarm.route);
                let next = alarm.current_step as usize + 1;
                if next > route.steps.len() {
                    bail!("there is no further step to escalate to");
                }
                self.event(
                    alarm.id,
                    actor,
                    "escalate",
                    None,
                    note.as_deref(),
                    json!({ "step": next }),
                )
                .await?;
                // Later steps keep their spacing, counted from now.
                self.cancel(alarm.id, &["step"]).await?;
                if state == AlarmState::Triggered {
                    let base = route.steps[next - 1].delay;
                    for (i, s) in route.steps.iter().enumerate().skip(next) {
                        self.schedule(
                            Some(alarm.id),
                            "step",
                            i as i64 + 1,
                            self.now() + (s.delay - base).max(0),
                            None,
                        )
                        .await?;
                    }
                }
                if alarm.held {
                    sqlx::query("UPDATE alarms SET held = 0 WHERE id = ?")
                        .bind(alarm.id)
                        .execute(&self.db)
                        .await?;
                }
                self.run_step(alarm, next).await
            }
            Action::AllClear { reason, details } => {
                if state == AlarmState::Resolved {
                    bail!("this alarm is already resolved");
                }
                if !alarm.is_drill {
                    // Silence the series in Grafana until the source recovers.
                    let comment = format!(
                        "All clear in Lockdown ({}){}",
                        reason.label(),
                        details
                            .as_deref()
                            .map(|d| format!(": {d}"))
                            .unwrap_or_default()
                    );
                    match self
                        .grafana
                        .create_silence(&alarm.labels(), self.now() + ALL_CLEAR_SILENCE, &comment)
                        .await
                    {
                        Ok(sid) => {
                            sqlx::query("UPDATE alarms SET silence_id = ? WHERE id = ?")
                                .bind(&sid)
                                .bind(alarm.id)
                                .execute(&self.db)
                                .await?;
                        }
                        Err(e) => {
                            tracing::warn!(alarm = alarm.id, "couldn't create silence: {e:#}")
                        }
                    }
                }
                self.resolve(
                    alarm,
                    "all_clear",
                    actor,
                    Some(reason.label()),
                    details.as_deref(),
                )
                .await
            }
            Action::Reopen { reason } => {
                if !(state == AlarmState::Resolved
                    && alarm.resolved_by.as_deref() == Some("all_clear")
                    && alarm.source_firing)
                {
                    bail!("only an alarm cleared with All clear, whose source is still firing, can be reopened");
                }
                if let Some(sid) = &alarm.silence_id {
                    if let Err(e) = self.grafana.delete_silence(sid).await {
                        tracing::warn!("couldn't remove silence {sid}: {e:#}");
                    }
                }
                sqlx::query("DELETE FROM alarm_acks WHERE alarm_id = ?")
                    .bind(alarm.id)
                    .execute(&self.db)
                    .await?;
                sqlx::query(
                    "UPDATE alarms SET state = 'triggered', resolved_at = NULL, resolved_by = NULL,
                        silence_id = NULL, current_step = 0, level = original_level WHERE id = ?",
                )
                .bind(alarm.id)
                .execute(&self.db)
                .await?;
                // Fresh deliveries from step 1.
                sqlx::query(
                    "DELETE FROM deliveries WHERE alarm_id = ? AND kind IN ('push', 'desktop')",
                )
                .bind(alarm.id)
                .execute(&self.db)
                .await?;
                self.event(
                    alarm.id,
                    actor,
                    "reopen",
                    reason.as_deref(),
                    None,
                    json!({}),
                )
                .await?;
                let a = db::alarm(&self.db, alarm.id)
                    .await?
                    .context("alarm vanished")?;
                self.start_escalation(&a).await
            }
            Action::Note { note } => {
                if note.trim().is_empty() {
                    bail!("the note is empty");
                }
                self.event(alarm.id, actor, "note", None, Some(&note), json!({}))
                    .await
            }
        }
    }

    async fn ack(
        &self,
        alarm: &AlarmRow,
        person: &str,
        actor: &Actor,
        note: Option<&str>,
    ) -> Result<()> {
        let now = self.now();
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO alarm_acks (alarm_id, person_id, acked_at, device_id) VALUES (?, ?, ?, ?)",
        )
        .bind(alarm.id)
        .bind(person)
        .bind(now)
        .bind(&actor.device)
        .execute(&self.db)
        .await?
        .rows_affected();
        if inserted == 0 {
            // Already acked; a note still gets recorded.
            if let Some(n) = note.filter(|n| !n.trim().is_empty()) {
                self.event(alarm.id, actor, "note", None, Some(n), json!({}))
                    .await?;
            }
            return Ok(());
        }
        self.event(alarm.id, actor, "ack", None, note, json!({}))
            .await?;

        if alarm.state() == AlarmState::Triggered {
            // The first ack stops later escalation steps (D16).
            sqlx::query(
                "UPDATE alarms SET state = 'acknowledged', first_acked_at = COALESCE(first_acked_at, ?),
                    waiting = 0 WHERE id = ?",
            )
            .bind(now)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
            self.cancel(alarm.id, &["step"]).await?;
            if !alarm.is_drill {
                let name = self.names(&[person.to_string()]).await?.join("");
                self.annotate(
                    format!("Lockdown: {} acknowledged by {name}", alarm.title),
                    vec!["lockdown", "acknowledged"],
                );
            }
            let settings = db::route_settings(&self.db, &alarm.route).await?;
            if let Some(mins) = settings.ack_timeout_minutes.filter(|m| *m > 0) {
                self.cancel(alarm.id, &["ack_timeout"]).await?;
                self.schedule(Some(alarm.id), "ack_timeout", 0, now + mins * MINUTE, None)
                    .await?;
            }
        }

        // Their phone's alert can go; others keep theirs.
        if let Some(p) = db::person(&self.db, person).await? {
            if let Some(service) = &p.ha_notify_service {
                if let Err(e) = self.notifier.clear_push(service, alarm.id).await {
                    tracing::debug!("clear push failed: {e:#}");
                }
            }
        }

        if alarm.kind == "event" {
            let a = db::alarm(&self.db, alarm.id)
                .await?
                .context("alarm vanished")?;
            self.resolve(&a, "event_ack", actor, None, None).await?;
        } else if self.unacked_recipients(alarm.id).await?.is_empty() {
            self.cancel(alarm.id, &["repeat"]).await?;
        }
        Ok(())
    }

    /// Back to Triggered: clears every ack, full alerts return, escalation
    /// continues from the current step with fresh timers.
    async fn unack(
        &self,
        alarm: &AlarmRow,
        actor: &Actor,
        reason: Option<&str>,
        why: &str,
    ) -> Result<()> {
        sqlx::query("DELETE FROM alarm_acks WHERE alarm_id = ?")
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        sqlx::query("UPDATE alarms SET state = 'triggered' WHERE id = ?")
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        self.cancel(alarm.id, &["snooze_end", "ack_timeout", "step", "repeat"])
            .await?;
        self.event(
            alarm.id,
            actor,
            "unack",
            reason,
            None,
            json!({ "why": why }),
        )
        .await?;
        let alarm = db::alarm(&self.db, alarm.id)
            .await?
            .context("alarm vanished")?;

        // Full alerts again for everyone already notified.
        let people = db::people(&self.db).await?;
        let endpoints: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT DISTINCT person_id, device_id FROM deliveries
             WHERE alarm_id = ? AND kind IN ('push', 'desktop') ORDER BY person_id",
        )
        .bind(alarm.id)
        .fetch_all(&self.db)
        .await?;
        for (person, device) in endpoints {
            let Some(p) = people.iter().find(|p| p.id == person) else {
                continue;
            };
            let ep = match device {
                Some(d) => Endpoint::Desktop { person, device: d },
                None => Endpoint::Phone { person },
            };
            self.send(&alarm, p, &ep, alarm.current_step, PushKind::Alert)
                .await?;
        }
        self.ensure_repeat(&alarm).await?;

        let route = self.route(&alarm.route);
        let cur = alarm.current_step.max(1) as usize;
        if let Some(cur_def) = route.steps.get(cur - 1) {
            for (i, s) in route.steps.iter().enumerate().skip(cur) {
                self.schedule(
                    Some(alarm.id),
                    "step",
                    i as i64 + 1,
                    self.now() + (s.delay - cur_def.delay).max(0),
                    None,
                )
                .await?;
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- presence & Follow

    /// Records a presence value. If it changed, Follow re-checks unacked
    /// alarms once the change has held for the settle time.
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
        let now = self.now();
        if self
            .presence
            .set(&self.db, person, field, value, now)
            .await?
        {
            tracing::debug!(person, field = field.as_str(), ?value, "presence changed");
            self.schedule(
                None,
                "follow",
                0,
                now + SETTLE,
                Some(json!({ "person": person, "field": field.as_str(), "value": value })),
            )
            .await?;
        }
        Ok(())
    }

    /// Follow: re-resolve the current step of every unacked alarm and send
    /// to anyone who now matches.
    async fn follow_all(&self) -> Result<()> {
        let alarms: Vec<AlarmRow> = sqlx::query_as(&format!(
            "SELECT {} FROM alarms WHERE state = 'triggered' AND held = 0 AND current_step > 0 AND level > 0",
            db::ALARM_COLS
        ))
        .fetch_all(&self.db)
        .await?;
        for alarm in alarms {
            let route = self.route(&alarm.route);
            let Some(def) = route.steps.get(alarm.current_step as usize - 1) else {
                continue;
            };
            let chain = self.chain(&def.chain_slug).await?;
            let (resolution, sent) = self
                .deliver_chain(&alarm, &chain, alarm.current_step as usize)
                .await?;
            let waiting = resolution.outcome == Outcome::Waiting;
            if waiting != alarm.waiting {
                sqlx::query("UPDATE alarms SET waiting = ? WHERE id = ?")
                    .bind(waiting)
                    .bind(alarm.id)
                    .execute(&self.db)
                    .await?;
            }
            if sent > 0 {
                let names = self.names(&resolution.people()).await?;
                self.event(
                    alarm.id,
                    &Actor::default(),
                    "rerouted",
                    None,
                    None,
                    json!({ "people": names, "text": format!("Follow: now reaching {}", names.join(", ")) }),
                )
                .await?;
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- views

    /// The highest active level and count, for MQTT and the metrics.
    pub async fn summary(&self) -> Result<Summary> {
        let active = db::active_alarms(&self.db).await?;
        Ok(Summary {
            level: active.iter().map(|a| a.level).max().unwrap_or(0),
            unacked_level: active
                .iter()
                .filter(|a| a.state() == AlarmState::Triggered && !a.held)
                .map(|a| a.level)
                .max()
                .unwrap_or(0),
            active_count: active.len(),
            drill: active.iter().any(|a| a.is_drill),
            alarms: active
                .iter()
                .map(|a| SummaryAlarm {
                    id: a.id,
                    title: a.title.clone(),
                    level: a.level,
                    state: a.state.clone(),
                    drill: a.is_drill,
                })
                .collect(),
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    /// Highest level among active alarms, 0 if none.
    pub level: i64,
    /// Highest level among alarms nobody has acked yet.
    pub unacked_level: i64,
    pub active_count: usize,
    pub drill: bool,
    pub alarms: Vec<SummaryAlarm>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SummaryAlarm {
    pub id: i64,
    pub title: String,
    pub level: i64,
    pub state: String,
    pub drill: bool,
}

fn step_text(step: usize, chain: &str, names: &[String], outcome: &Outcome) -> String {
    let who = match outcome {
        Outcome::Waiting => "waiting for someone to match".to_string(),
        Outcome::Skipped => "nobody matched, skipped".to_string(),
        _ if names.is_empty() => "nobody reachable".to_string(),
        Outcome::EmergencyEveryone => format!("everyone, every device ({})", names.join(", ")),
        Outcome::CriticalNeverWaits => format!(
            "nobody matched, so everyone's phones ({})",
            names.join(", ")
        ),
        _ => names.join(", "),
    };
    format!("Step {step}: {chain}: {who}")
}
