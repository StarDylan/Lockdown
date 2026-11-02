//! Engine scenarios from `docs/user-stories.md`, against fake Grafana and
//! Home Assistant with a hand-moved clock.

use crate::db::{self, PersonRow};
use crate::engine::{Action, Actor, ClearReason, Engine, EngineConfig, IncomingAlert, Source};
use crate::grafana::{ActiveAlert, ActiveAlertStatus, ContactPoint, GrafanaOps, Labels};
use crate::notify::{Notifier, PushKind, PushMessage};
use crate::presence::Field;
use crate::time::{FakeClock, MINUTE, SECOND};
use anyhow::Result;
use async_trait::async_trait;
use lockdown_protocol::{AgentAlarm, AlarmState, Level};
use serde_json::Value;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct FakeHa {
    pushes: Mutex<Vec<PushMessage>>,
    cleared: Mutex<Vec<(String, i64)>>,
}

impl FakeHa {
    fn take(&self) -> Vec<PushMessage> {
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
struct FakeGrafana {
    silences: Mutex<Vec<(String, Labels)>>,
    deleted: Mutex<Vec<String>>,
}

#[async_trait]
impl GrafanaOps for FakeGrafana {
    async fn policy_tree(&self) -> Result<Value> {
        Ok(serde_json::json!({"receiver": "email"}))
    }
    async fn put_policy_tree(&self, _: &Value) -> Result<()> {
        Ok(())
    }
    async fn upsert_contact_point(&self, cp: &ContactPoint) -> Result<String> {
        Ok(cp.uid.clone())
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

struct World {
    engine: Arc<Engine>,
    clock: Arc<FakeClock>,
    ha: Arc<FakeHa>,
    grafana: Arc<FakeGrafana>,
}

// 2026-11-02 02:14:00 UTC; the exact time doesn't matter.
const START: i64 = 1_793_585_640_000;

async fn world() -> World {
    let pool = db::memory().await.unwrap();
    world_on(pool, Arc::new(FakeClock::new(START))).await
}

async fn world_on(pool: sqlx::SqlitePool, clock: Arc<FakeClock>) -> World {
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
                ha_awake_entity: None,
                ha_calendar_entity: None,
                roles: roles.into(),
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

fn labels(pairs: &[(&str, &str)]) -> Labels {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

impl World {
    async fn fire(&self, pairs: &[(&str, &str)]) -> i64 {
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

    async fn resolve(&self, pairs: &[(&str, &str)]) {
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

    async fn advance(&self, ms: i64) {
        self.clock.advance(ms);
        self.engine.run_due().await.unwrap();
    }

    async fn ack(&self, id: i64, who: &str, note: Option<&str>) -> Result<()> {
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

    async fn alarm(&self, id: i64) -> db::AlarmRow {
        db::alarm(&self.engine.db, id).await.unwrap().unwrap()
    }

    async fn away(&self, who: &str) {
        self.engine
            .presence_changed(who, Field::Home, Some(false))
            .await
            .unwrap();
    }

    async fn events(&self, id: i64) -> Vec<String> {
        db::alarm_events(&self.engine.db, id)
            .await
            .unwrap()
            .into_iter()
            .map(|e| e.action)
            .collect()
    }
}

fn who(pushes: &[PushMessage]) -> Vec<String> {
    let mut v: Vec<String> = pushes.iter().map(|p| p.person_id.clone()).collect();
    v.sort();
    v
}

#[tokio::test]
async fn story_1_fridge_door() {
    let w = world().await;
    let fridge = [("alertname", "Fridge too warm"), ("severity", "warning")];
    let id = w.fire(&fridge).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert!(p
        .iter()
        .all(|m| m.level == Level::Warning && m.kind == PushKind::Alert));

    // Grafana repeats its webhook: no duplicate deliveries.
    assert_eq!(w.fire(&fridge).await, id);
    assert!(w.ha.take().is_empty());

    w.advance(2 * MINUTE).await;
    w.ack(id, "sam", None).await.unwrap();
    assert_eq!(w.alarm(id).await.state(), AlarmState::Acknowledged);
    assert_eq!(
        w.ha.cleared.lock().unwrap().as_slice(),
        [("mobile_app_sams_iphone".to_string(), id)]
    );

    // The hourly repeat goes to Dylan only.
    w.advance(60 * MINUTE).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan"]);
    assert_eq!(p[0].kind, PushKind::Repeat);

    w.resolve(&fridge).await;
    let a = w.alarm(id).await;
    assert_eq!(a.state(), AlarmState::Resolved);
    assert_eq!(a.resolved_by.as_deref(), Some("grafana"));
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert!(p.iter().all(|m| m.kind == PushKind::AllClear));
}

#[tokio::test]
async fn story_5_garage_while_dylan_is_away() {
    let w = world().await;
    w.away("dylan").await;
    w.fire(&[
        ("alertname", "Garage open"),
        ("severity", "warning"),
        ("route", "home"),
    ])
    .await;
    assert_eq!(who(&w.ha.take()), ["sam"]);
}

#[tokio::test]
async fn story_6_medication_with_backup() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Medication"),
            ("severity", "warning"),
            ("route", "with-backup"),
            ("person", "sam"),
            ("backup", "dylan"),
        ])
        .await;
    assert_eq!(who(&w.ha.take()), ["sam"]);
    w.advance(15 * MINUTE).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["sam"]);
    assert_eq!(p[0].kind, PushKind::Repeat);
    w.advance(15 * MINUTE).await;
    let p = w.ha.take();
    // 9:30: Sam's repeat and step 2 for Dylan.
    assert!(p
        .iter()
        .any(|m| m.person_id == "dylan" && m.kind == PushKind::Alert));
    assert_eq!(w.alarm(id).await.current_step, 2);
}

#[tokio::test]
async fn story_7_freezer_at_2_am() {
    let w = world().await;
    let freezer = [
        ("alertname", "Freezer failing"),
        ("severity", "critical"),
        ("route", "critical"),
    ];
    let id = w.fire(&freezer).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan"], "step 1 is the admin");
    assert_eq!(p[0].level, Level::Critical);

    // Repeats every 2 min while Dylan sleeps.
    w.advance(2 * MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan"]);

    // 2:24 AM step 2, whoever's home: adds Sam (Dylan isn't re-alerted).
    w.advance(8 * MINUTE).await;
    let p = w.ha.take();
    assert!(p
        .iter()
        .any(|m| m.person_id == "sam" && m.kind == PushKind::Alert));
    assert!(!p
        .iter()
        .any(|m| m.person_id == "dylan" && m.kind == PushKind::Alert));

    // 2:25 AM Sam acks with a note: step 3 is cancelled.
    w.advance(MINUTE).await;
    w.ha.take();
    w.ack(id, "sam", Some("Going down to check it now"))
        .await
        .unwrap();
    w.advance(15 * MINUTE).await;
    let a = w.alarm(id).await;
    assert_eq!(a.current_step, 2);
    assert_eq!(
        a.level(),
        Level::Critical,
        "no raise to Level 4 after an ack"
    );
    // Dylan keeps getting repeats until Dylan acks.
    assert!(w.ha.take().iter().all(|m| m.person_id == "dylan"));
    w.ack(id, "dylan", None).await.unwrap();
    w.advance(10 * MINUTE).await;
    assert!(w.ha.take().is_empty());

    // Sam presses All clear: a silence until the source recovers.
    w.engine
        .act(
            id,
            Action::AllClear {
                reason: ClearReason::Fixed,
                details: Some("Door was ajar behind the ice tray".into()),
            },
            &Actor::person("sam", "hub page"),
        )
        .await
        .unwrap();
    let a = w.alarm(id).await;
    assert_eq!(a.resolved_by.as_deref(), Some("all_clear"));
    assert!(a.source_firing);
    assert_eq!(a.silence_id.as_deref(), Some("silence-1"));

    // While silenced, Grafana still firing doesn't make a new alarm.
    assert_eq!(w.fire(&freezer).await, id);

    // 3:05 AM Grafana resolves: the silence is removed.
    w.resolve(&freezer).await;
    assert_eq!(w.grafana.deleted.lock().unwrap().as_slice(), ["silence-1"]);
    assert!(!w.alarm(id).await.source_firing);

    // 9:12 AM Dylan adds a note.
    w.engine
        .act(
            id,
            Action::Note {
                note: "Buying a door alarm".into(),
            },
            &Actor::person("dylan", "Mac"),
        )
        .await
        .unwrap();
    let ev = w.events(id).await;
    assert_eq!(
        ev,
        [
            "triggered",
            "step",
            "step",
            "ack",
            "ack",
            "all_clear",
            "resolved",
            "note"
        ]
    );
}

#[tokio::test]
async fn critical_route_raises_to_level_4_when_nobody_acks() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Freezer failing"),
            ("severity", "critical"),
            ("route", "critical"),
        ])
        .await;
    w.advance(20 * MINUTE).await;
    let a = w.alarm(id).await;
    assert_eq!(a.current_step, 3);
    assert_eq!(a.level(), Level::Emergency);
    let p = w.ha.take();
    let raised: Vec<_> = p
        .iter()
        .filter(|m| m.level == Level::Emergency && m.kind == PushKind::Alert)
        .collect();
    assert_eq!(
        who(&raised.into_iter().cloned().collect::<Vec<_>>()),
        ["dylan", "sam"]
    );
    assert!(p.iter().any(|m| m.title.starts_with("CODE RED")));
    // Level 4 repeats every minute.
    w.advance(MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}

#[tokio::test]
async fn story_8_smoke_reaches_everyone_and_repeats_every_minute() {
    let w = world().await;
    // Both away and asleep: Level 4 ignores it (safety rule 1).
    w.away("dylan").await;
    w.away("sam").await;
    let id = w
        .fire(&[
            ("alertname", "Smoke in the kitchen"),
            ("severity", "emergency"),
        ])
        .await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert!(p[0].title.starts_with("CODE RED · "));
    assert_eq!(w.alarm(id).await.route, "household");

    w.advance(25 * SECOND).await;
    w.ack(id, "dylan", None).await.unwrap();
    w.advance(35 * SECOND).await;
    assert_eq!(who(&w.ha.take()), ["sam"], "Sam still gets repeats");
    w.ack(id, "sam", None).await.unwrap();
    w.advance(MINUTE).await;
    assert!(w.ha.take().is_empty());
}

#[tokio::test]
async fn story_4_washer_waits_for_someone_home_then_ends_on_ack() {
    let w = world().await;
    w.away("dylan").await;
    w.away("sam").await;
    w.advance(3 * MINUTE).await;
    let id = w
        .fire(&[
            ("alertname", "Washer finished"),
            ("severity", "notice"),
            ("route", "home-wait"),
            ("kind", "event"),
        ])
        .await;
    assert!(w.ha.take().is_empty());
    assert!(w.alarm(id).await.waiting);

    // Hours later Sam gets home; after the 2-minute settle Sam is told.
    w.advance(4 * 60 * MINUTE + 38 * MINUTE).await;
    w.engine
        .presence_changed("sam", Field::Home, Some(true))
        .await
        .unwrap();
    w.advance(MINUTE).await;
    assert!(w.ha.take().is_empty(), "not before the settle time");
    w.advance(MINUTE).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["sam"]);
    assert!(p[0].message.contains("4 h 40 min ago"), "{}", p[0].message);
    assert!(!w.alarm(id).await.waiting);

    // An event ends when acked.
    w.ack(id, "sam", None).await.unwrap();
    let a = w.alarm(id).await;
    assert_eq!(a.state(), AlarmState::Resolved);
    assert_eq!(a.resolved_by.as_deref(), Some("event_ack"));
    // Grafana still firing the same series doesn't start it again.
    let again = w
        .fire(&[
            ("alertname", "Washer finished"),
            ("severity", "notice"),
            ("route", "home-wait"),
            ("kind", "event"),
        ])
        .await;
    assert_eq!(again, id);
}

#[tokio::test]
async fn safety_4_brief_presence_changes_dont_reroute() {
    let w = world().await;
    w.away("dylan").await;
    w.away("sam").await;
    w.advance(3 * MINUTE).await;
    let id = w
        .fire(&[
            ("alertname", "Washer finished"),
            ("severity", "notice"),
            ("route", "home-wait"),
        ])
        .await;
    // Sam pops home for a minute and leaves again.
    w.engine
        .presence_changed("sam", Field::Home, Some(true))
        .await
        .unwrap();
    w.advance(MINUTE).await;
    w.away("sam").await;
    w.advance(5 * MINUTE).await;
    assert!(w.ha.take().is_empty());
    assert!(w.alarm(id).await.waiting);
}

#[tokio::test]
async fn safety_2_level_3_never_waits() {
    let w = world().await;
    w.away("dylan").await;
    w.away("sam").await;
    w.fire(&[
        ("alertname", "Leak"),
        ("severity", "critical"),
        ("route", "home-wait"),
    ])
    .await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}

#[tokio::test]
async fn safety_6_drills_are_labelled() {
    let w = world().await;
    let id = w
        .engine
        .drill(Level::Critical, None, &Actor::person("dylan", "API"))
        .await
        .unwrap();
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert!(p
        .iter()
        .all(|m| m.is_drill && m.title.starts_with("DRILL · ")));
    w.engine
        .act(
            id,
            Action::AllClear {
                reason: ClearReason::PlannedWork,
                details: None,
            },
            &Actor::person("dylan", "API"),
        )
        .await
        .unwrap();
    assert!(
        w.grafana.silences.lock().unwrap().is_empty(),
        "drills never silence Grafana"
    );
    let a = w.alarm(id).await;
    assert!(a.is_drill && !a.source_firing);
    assert!(w
        .ha
        .take()
        .iter()
        .all(|m| m.title.starts_with("DRILL · All clear")));
}

#[tokio::test]
async fn level_0_is_recorded_but_never_delivered() {
    let w = world().await;
    let id = w
        .fire(&[("alertname", "Backup finished"), ("severity", "info")])
        .await;
    assert!(w.ha.take().is_empty());
    assert!(w.alarm(id).await.is_active());
}

#[tokio::test]
async fn mark_as_triggered_brings_alerts_and_escalation_back() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Freezer failing"),
            ("severity", "critical"),
            ("route", "critical"),
        ])
        .await;
    w.ha.take();
    w.advance(MINUTE).await;
    w.ack(id, "dylan", None).await.unwrap();
    w.advance(30 * MINUTE).await;
    assert_eq!(w.alarm(id).await.current_step, 1);
    assert!(w.ha.take().is_empty());

    w.engine
        .act(
            id,
            Action::Unack {
                reason: Some("Still warm".into()),
            },
            &Actor::person("dylan", "Mac"),
        )
        .await
        .unwrap();
    assert_eq!(w.alarm(id).await.state(), AlarmState::Triggered);
    assert_eq!(who(&w.ha.take()), ["dylan"], "full alert again");
    // Step 2 is 10 min after step 1, counted from now.
    w.advance(10 * MINUTE).await;
    assert_eq!(w.alarm(id).await.current_step, 2);
}

#[tokio::test]
async fn snooze_returns_to_triggered() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "NAS disk"),
            ("severity", "notice"),
            ("route", "admin"),
        ])
        .await;
    w.ack(id, "dylan", None).await.unwrap();
    let until = w.clock.now_ms() + 60 * MINUTE;
    w.engine
        .act(
            id,
            Action::Snooze { until, note: None },
            &Actor::person("dylan", "Mac"),
        )
        .await
        .unwrap();
    w.advance(59 * MINUTE).await;
    assert_eq!(w.alarm(id).await.state(), AlarmState::Acknowledged);
    w.advance(MINUTE).await;
    assert_eq!(w.alarm(id).await.state(), AlarmState::Triggered);
    assert!(w.events(id).await.contains(&"unack".to_string()));
}

#[tokio::test]
async fn actions_check_the_state() {
    let w = world().await;
    let id = w
        .fire(&[("alertname", "Fridge"), ("severity", "warning")])
        .await;
    let dylan = Actor::person("dylan", "API");
    assert!(w
        .engine
        .act(id, Action::Unack { reason: None }, &dylan)
        .await
        .is_err());
    assert!(w
        .engine
        .act(
            id,
            Action::Snooze {
                until: w.clock.now_ms() + MINUTE,
                note: None
            },
            &dylan
        )
        .await
        .is_err());
    assert!(w
        .engine
        .act(id, Action::Reopen { reason: None }, &dylan)
        .await
        .is_err());
    assert!(w
        .engine
        .act(id, Action::Note { note: " ".into() }, &dylan)
        .await
        .is_err());
    assert!(
        w.engine
            .act(id, Action::EscalateNow { note: None }, &dylan)
            .await
            .is_err(),
        "household has one step"
    );
}

#[tokio::test]
async fn reopen_after_all_clear_while_still_firing() {
    let w = world().await;
    let labels = [("alertname", "Fridge"), ("severity", "warning")];
    let id = w.fire(&labels).await;
    let dylan = Actor::person("dylan", "API");
    w.engine
        .act(
            id,
            Action::AllClear {
                reason: ClearReason::FalseAlarm,
                details: None,
            },
            &dylan,
        )
        .await
        .unwrap();
    w.ha.take();
    w.engine
        .act(
            id,
            Action::Reopen {
                reason: Some("It's real".into()),
            },
            &dylan,
        )
        .await
        .unwrap();
    let a = w.alarm(id).await;
    assert_eq!(a.state(), AlarmState::Triggered);
    assert!(a.silence_id.is_none());
    assert_eq!(w.grafana.deleted.lock().unwrap().as_slice(), ["silence-1"]);
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}

#[tokio::test]
async fn depends_stays_quiet_while_the_parent_is_active() {
    let w = world().await;
    let power = [("alertname", "Power cut"), ("severity", "critical")];
    w.fire(&power).await;
    w.ha.take();
    let child = w
        .fire(&[
            ("alertname", "Fridge"),
            ("severity", "warning"),
            ("depends", "Power cut"),
        ])
        .await;
    assert!(w.ha.take().is_empty());
    assert!(w.alarm(child).await.held);

    w.resolve(&power).await;
    let p = w.ha.take();
    assert!(p
        .iter()
        .any(|m| m.alarm_id == child && m.kind == PushKind::Alert));
    assert!(!w.alarm(child).await.held);
}

fn active(pairs: &[(&str, &str)], state: &str, silenced: bool) -> ActiveAlert {
    ActiveAlert {
        labels: labels(pairs),
        annotations: Labels::new(),
        fingerprint: None,
        status: ActiveAlertStatus {
            state: state.into(),
            silenced_by: if silenced { vec!["s".into()] } else { vec![] },
            inhibited_by: vec![],
        },
    }
}

#[tokio::test]
async fn reconciliation_finds_missed_alerts_and_resolves_gone_ones() {
    let w = world().await;
    let leak = [("alertname", "Leak"), ("severity", "critical")];
    let other = [("alertname", "CPU hot")]; // not a Lockdown alert
    w.engine
        .reconcile(vec![
            active(&leak, "active", false),
            active(&other, "active", false),
        ])
        .await
        .unwrap();
    let alarms = db::active_alarms(&w.engine.db).await.unwrap();
    assert_eq!(alarms.len(), 1);
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);

    // Next pass: unchanged, nothing new.
    w.engine
        .reconcile(vec![active(&leak, "active", false)])
        .await
        .unwrap();
    assert!(w.ha.take().is_empty());

    // Gone from Grafana: resolved.
    w.engine.reconcile(vec![]).await.unwrap();
    assert!(db::active_alarms(&w.engine.db).await.unwrap().is_empty());
}

#[tokio::test]
async fn reconciliation_respects_silences_and_quiet_hours_except_level_4() {
    let w = world().await;
    let fridge = [("alertname", "Fridge"), ("severity", "warning")];
    let smoke = [("alertname", "Smoke"), ("severity", "emergency")];
    let freezer = [("alertname", "Freezer"), ("severity", "emergency")];
    w.engine
        .reconcile(vec![
            active(&fridge, "suppressed", false), // quiet hours
            active(&smoke, "suppressed", false),  // quiet hours, but Level 4
            active(&freezer, "suppressed", true), // silenced by Dylan
        ])
        .await
        .unwrap();
    let alarms = db::active_alarms(&w.engine.db).await.unwrap();
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0].alertname, "Smoke");
}

#[tokio::test]
async fn timers_survive_a_restart() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Freezer failing"),
            ("severity", "critical"),
            ("route", "critical"),
        ])
        .await;
    w.ha.take();
    let pool = w.engine.db.clone();
    let clock = w.clock.clone();
    drop(w);

    let w2 = world_on(pool, clock).await; // "restart": a new engine, same database
    w2.advance(10 * MINUTE).await;
    assert_eq!(w2.alarm(id).await.current_step, 2);
    assert!(w2.ha.take().iter().any(|m| m.person_id == "sam"));
}

#[tokio::test]
async fn iphone_action_identifiers_ack_the_right_person() {
    let w = world().await;
    let id = w
        .fire(&[("alertname", "Fridge"), ("severity", "warning")])
        .await;
    let p = w.ha.take();
    let sams = p.iter().find(|m| m.person_id == "sam").unwrap();
    let data = crate::ha::push_service_data(sams);
    let action = data["data"]["actions"][0]["action"].as_str().unwrap();
    let parsed = crate::notify::parse_action(action).unwrap();
    assert_eq!((parsed.alarm_id, parsed.person_id.as_str()), (id, "sam"));
}

impl FakeClock {
    fn now_ms(&self) -> i64 {
        crate::time::Clock::now(self)
    }
}
