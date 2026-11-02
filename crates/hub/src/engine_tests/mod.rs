//! Engine scenarios from `docs/user-stories.md`, against fake Grafana and
//! Home Assistant with a hand-moved clock.

use crate::db::{self, PersonRow};
use crate::engine::{Action, Actor, Engine, EngineConfig, IncomingAlert, Source};
use crate::grafana::{ActiveAlert, ActiveAlertStatus, ContactPoint, GrafanaOps, Labels};
use crate::notify::{Notifier, PushMessage};
use crate::presence::Field;
use crate::time::{FakeClock, MINUTE};
use anyhow::Result;
use async_trait::async_trait;
use lockdown_protocol::AgentAlarm;
use serde_json::Value;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct FakeHa {
    pub(super) pushes: Mutex<Vec<PushMessage>>,
    pub(super) cleared: Mutex<Vec<(String, i64)>>,
}

impl FakeHa {
    pub(super) fn take(&self) -> Vec<PushMessage> {
        std::mem::take(&mut *self.pushes.lock().unwrap())
    }
}

#[async_trait]
impl Notifier for FakeHa {
    async fn push(&self, msg: &PushMessage) -> Result<()> {
        self.pushes.lock().unwrap().push(msg.clone());
        Ok(())
    }
    async fn clear_push(&self, service: &str, alarm_id: i64) -> Result<()> {
        self.cleared
            .lock()
            .unwrap()
            .push((service.to_string(), alarm_id));
        Ok(())
    }
    async fn desktop_alert(&self, _: &str, _: &AgentAlarm) -> Result<()> {
        anyhow::bail!("no agents in tests")
    }
}

#[derive(Default)]
pub(super) struct FakeGrafana {
    pub(super) silences: Mutex<Vec<(String, Labels)>>,
    pub(super) deleted: Mutex<Vec<String>>,
}

#[async_trait]
impl GrafanaOps for FakeGrafana {
    async fn policy_tree(&self) -> Result<Value> {
        Ok(serde_json::json!({"receiver": "email"}))
    }
    async fn put_policy_tree(&self, _: &Value) -> Result<()> {
        Ok(())
    }
    async fn mute_timings(&self) -> Result<Value> {
        Ok(serde_json::json!([]))
    }
    async fn upsert_contact_point(&self, cp: &ContactPoint) -> Result<String> {
        Ok(cp.uid.clone())
    }
    async fn delete_contact_point(&self, _: &str) -> Result<()> {
        Ok(())
    }
    async fn active_alerts(&self) -> Result<Vec<ActiveAlert>> {
        Ok(vec![])
    }
    async fn create_silence(&self, labels: &Labels, _: i64, _: &str) -> Result<String> {
        let mut s = self.silences.lock().unwrap();
        let id = format!("silence-{}", s.len() + 1);
        s.push((id.clone(), labels.clone()));
        Ok(id)
    }
    async fn delete_silence(&self, id: &str) -> Result<()> {
        self.deleted.lock().unwrap().push(id.to_string());
        Ok(())
    }
    async fn annotate(&self, _: i64, _: &str, _: &[&str]) -> Result<()> {
        Ok(())
    }
}

pub(super) struct World {
    pub(super) engine: Arc<Engine>,
    pub(super) clock: Arc<FakeClock>,
    pub(super) ha: Arc<FakeHa>,
    pub(super) grafana: Arc<FakeGrafana>,
}

// 2026-11-02 02:14:00 UTC; the exact time doesn't matter.
pub(super) const START: i64 = 1_793_585_640_000;

pub(super) async fn world() -> World {
    let pool = db::memory().await.unwrap();
    world_on(pool, Arc::new(FakeClock::new(START))).await
}

pub(super) async fn world_on(pool: sqlx::SqlitePool, clock: Arc<FakeClock>) -> World {
    let ha = Arc::new(FakeHa::default());
    let grafana = Arc::new(FakeGrafana::default());
    let engine = Engine::new(
        pool,
        clock.clone(),
        ha.clone(),
        grafana.clone(),
        EngineConfig {
            public_url: "http://hub:8080".into(),
        },
    )
    .await
    .unwrap();
    for (id, name, roles) in [("dylan", "Dylan", "admin,member"), ("sam", "Sam", "member")] {
        db::upsert_person(
            &engine.db,
            &PersonRow {
                id: id.into(),
                name: name.into(),
                ha_person_entity: Some(format!("person.{id}")),
                ha_notify_service: Some(format!("mobile_app_{id}s_iphone")),
                roles: roles.into(),
                ..PersonRow::default()
            },
            START,
        )
        .await
        .unwrap();
        engine
            .presence_changed(id, Field::Home, Some(true))
            .await
            .unwrap();
    }
    // Let the initial presence settle and clear the follow timers.
    clock.advance(3 * MINUTE);
    engine.run_due().await.unwrap();
    World {
        engine,
        clock,
        ha,
        grafana,
    }
}

pub(super) fn labels(pairs: &[(&str, &str)]) -> Labels {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

impl World {
    pub(super) async fn fire(&self, pairs: &[(&str, &str)]) -> i64 {
        self.engine
            .alert(IncomingAlert {
                labels: labels(pairs),
                annotations: Labels::new(),
                fingerprint: None,
                firing: true,
                source: Source::Webhook {
                    chain: "everyone".into(),
                },
            })
            .await
            .unwrap()
            .unwrap()
    }

    pub(super) async fn resolve(&self, pairs: &[(&str, &str)]) {
        self.engine
            .alert(IncomingAlert {
                labels: labels(pairs),
                annotations: Labels::new(),
                fingerprint: None,
                firing: false,
                source: Source::Webhook {
                    chain: "everyone".into(),
                },
            })
            .await
            .unwrap();
    }

    pub(super) async fn advance(&self, ms: i64) {
        self.clock.advance(ms);
        self.engine.run_due().await.unwrap();
    }

    pub(super) async fn ack(&self, id: i64, who: &str, note: Option<&str>) -> Result<()> {
        self.engine
            .act(
                id,
                Action::Ack {
                    note: note.map(str::to_string),
                },
                &Actor::person(who, "iPhone"),
            )
            .await
    }

    pub(super) async fn alarm(&self, id: i64) -> db::AlarmRow {
        db::alarm(&self.engine.db, id).await.unwrap().unwrap()
    }

    pub(super) async fn away(&self, who: &str) {
        self.engine
            .presence_changed(who, Field::Home, Some(false))
            .await
            .unwrap();
    }

    pub(super) async fn events(&self, id: i64) -> Vec<String> {
        db::alarm_events(&self.engine.db, id)
            .await
            .unwrap()
            .into_iter()
            .map(|e| e.action)
            .collect()
    }
}

pub(super) fn who(pushes: &[PushMessage]) -> Vec<String> {
    let mut v: Vec<String> = pushes.iter().map(|p| p.person_id.clone()).collect();
    v.sort();
    v
}

impl FakeClock {
    pub(super) fn now_ms(&self) -> i64 {
        crate::time::Clock::now(self)
    }
}

mod actions;
mod quiet;
mod reconcile;
mod safety;
mod stories;
