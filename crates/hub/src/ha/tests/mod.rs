//! The hub's side of Home Assistant, against a fake HA connection: what it
//! sends, how deliveries are recorded, presence, actions and the entities.

use super::proto::{In, Out};
use super::ws::handle;
use crate::db;
use crate::model::{MethodKind, Signal};
use crate::web::tests::{hub, Hub};
use crate::web::AppState;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod more;

/// Answers every call (failing the listed services) and keeps everything sent.
#[derive(Clone, Default)]
pub(crate) struct FakeHa {
    log: Arc<Mutex<Vec<Out>>>,
    pub failing: Arc<Mutex<Vec<String>>>,
}

impl FakeHa {
    pub fn connect(s: &Arc<AppState>) -> FakeHa {
        let fake = FakeHa::default();
        let (_, mut rx) = s.ha.attach();
        let (engine, ha, f) = (s.engine.clone(), s.ha.clone(), fake.clone());
        tokio::spawn(async move {
            while let Some(out) = rx.recv().await {
                if let Out::Call { id, service, .. } = &out {
                    let fail = f.failing.lock().unwrap().contains(service);
                    let error = fail.then(|| "Service not found".to_string());
                    handle(
                        &engine,
                        &ha,
                        In::CallResult {
                            id: *id,
                            ok: !fail,
                            error,
                        },
                    )
                    .await;
                }
                f.log.lock().unwrap().push(out);
            }
        });
        fake
    }
    pub fn sent(&self) -> Vec<Out> {
        self.log.lock().unwrap().clone()
    }
    /// Waits up to two seconds for something matching.
    pub async fn wait(&self, what: &str, f: impl Fn(&Out) -> bool) -> Out {
        for _ in 0..200 {
            if let Some(o) = self.sent().into_iter().find(|o| f(o)) {
                return o;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("HA was never sent {what}: {:#?}", self.sent());
    }
}

/// Waits up to two seconds for a condition on the hub.
pub(crate) async fn until<F: std::future::Future<Output = bool>>(what: &str, f: impl Fn() -> F) {
    for _ in 0..200 {
        if f().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

/// The hub with timers running, a policy that reaches Dylan, and Dylan's
/// iPhone (Dylan keeps the default rules: a critical push for high urgency).
pub(crate) async fn ready() -> (Hub, i64, i64) {
    let h = hub().await;
    let db = &h.state.engine.db;
    tokio::spawn(crate::engine::run_timers(h.state.engine.clone()));
    let dylan = db::people(db).await.unwrap()[0].id;
    let policy = db::PolicyFields {
        name: "Appliances escalation".into(),
        description: String::new(),
        repeat_count: 0,
        layers: vec![db::LayerFields {
            delay_min: 10,
            everyone: false,
            people: vec![dylan],
            conditions: vec![],
            if_unknown: Default::default(),
        }],
    };
    let pid = db::create_policy(db, &policy, 0).await.unwrap();
    let mut f = h.service.fields();
    f.policy_id = Some(pid);
    db::update_service(db, h.service.id, &f).await.unwrap();
    let phone = "notify.mobile_app_dylans_iphone";
    let iphone = db::create_contact_method(db, dylan, MethodKind::Push, "iPhone", phone, 0)
        .await
        .unwrap();
    (h, dylan, iphone)
}

/// Sends an action as HA would and waits for its answer.
pub(crate) async fn act(h: &Hub, ha: &FakeHa, id: u64, data: Value) -> Out {
    handle(&h.state.engine, &h.state.ha, In::Action { id, data }).await;
    ha.wait(
        "the action's result",
        |o| matches!(o, Out::ActionResult { id: i, .. } if *i == id),
    )
    .await
}

pub(crate) async fn timeline(h: &Hub, n: i64) -> Vec<String> {
    db::timeline(&h.state.engine.db, n)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.text)
        .collect()
}

/// Phase 3's "done when": an automation calls `lockdown.trigger`, Dylan's
/// iPhone gets a critical push, and its Acknowledge button acknowledges.
#[tokio::test]
async fn a_trigger_from_ha_pushes_to_dylan_and_the_button_acknowledges() {
    let (h, _dylan, iphone) = ready().await;
    let ha = FakeHa::connect(&h.state);
    let data = json!({"action": "trigger", "service": "Appliances", "title": "Freezer above -10 °F",
        "severity": "critical", "dedup": "freezer", "context": "automation.freezer_too_warm"});
    let Out::ActionResult { ok, answer, .. } = act(&h, &ha, 1, data).await else {
        unreachable!()
    };
    assert!(ok, "{answer}");
    let n = answer["incident"].as_i64().unwrap();
    let push = ha
        .wait(
            "the push",
            |o| matches!(o, Out::Call { service, .. } if service.starts_with("notify.")),
        )
        .await;
    let Out::Call { service, data, .. } = push else {
        unreachable!()
    };
    assert_eq!(service, "notify.mobile_app_dylans_iphone");
    assert_eq!(data["message"], "Freezer above -10 °F");
    assert_eq!(data["title"], format!("Emergency · Appliances · #{n}"));
    assert_eq!(data["data"]["push"]["interruption-level"], "critical");
    assert_eq!(data["data"]["push"]["sound"]["critical"], 1);
    assert_eq!(data["data"]["tag"], format!("lockdown-{n}"));
    let ack = format!("LOCKDOWN_ACK_{n}_{iphone}");
    assert_eq!(data["data"]["actions"][0]["action"], ack);
    assert_eq!(
        data["data"]["actions"][1]["uri"],
        format!("http://hub.test/incidents/{n}")
    );

    let i = db::incident(&h.state.engine.db, n).await.unwrap().unwrap();
    assert_eq!(i.source_kind.as_deref(), Some("home_assistant"));
    let log = timeline(&h, n).await;
    assert!(
        log.iter()
            .any(|t| t == "Notified Dylan by iPhone · critical push"),
        "{log:#?}"
    );

    let press = In::PushAction {
        action: ack,
        device: Some("dylans_iphone".into()),
    };
    handle(&h.state.engine, &h.state.ha, press).await;
    let db = h.state.engine.db.clone();
    until("acknowledged by Dylan", || {
        let db = db.clone();
        async move {
            let i = db::incident(&db, n).await.unwrap().unwrap();
            i.acknowledged_by_name.as_deref() == Some("Dylan")
        }
    })
    .await;
    let clear = ha
        .wait(
            "the clear",
            |o| matches!(o, Out::Call { data, .. } if data["message"] == "clear_notification"),
        )
        .await;
    let Out::Call { service, data, .. } = clear else {
        unreachable!()
    };
    assert_eq!(service, "notify.mobile_app_dylans_iphone");
    assert_eq!(data["data"]["tag"], format!("lockdown-{n}"));
}

#[tokio::test]
async fn deliveries_say_when_ha_is_away_or_refuses() {
    let (h, _, _) = ready().await;
    let e = &h.state.engine;
    let ev = crate::engine::Event::trigger("Freezer above -10 °F");
    let n = e
        .ingest(&h.service, None, ev)
        .await
        .unwrap()
        .incident
        .unwrap();
    let db = e.db.clone();
    until("a delivery", || {
        let db = db.clone();
        async move {
            let d = db::incident_deliveries(&db, n).await.unwrap();
            d.iter().any(|d| d.result == "not_connected")
        }
    })
    .await;
    let d = db::incident_deliveries(&db, n).await.unwrap();
    let away = d.iter().find(|d| d.result == "not_connected").unwrap();
    assert_eq!(
        away.reason.as_deref(),
        Some("Not sent: Home Assistant isn't connected. Whether Dylan is at a computer is unknown, so it ran anyway.")
    );

    let ha = FakeHa::connect(&h.state);
    ha.failing
        .lock()
        .unwrap()
        .push("notify.mobile_app_dylans_iphone".into());
    let ev = crate::engine::Event::trigger("Washer leaking");
    let n = e
        .ingest(&h.service, None, ev)
        .await
        .unwrap()
        .incident
        .unwrap();
    until("a failed delivery", || {
        let db = db.clone();
        async move {
            let d = db::incident_deliveries(&db, n).await.unwrap();
            d.iter().any(|d| d.result == "failed")
        }
    })
    .await;
    let d = db::incident_deliveries(&db, n).await.unwrap();
    let failed = d.iter().find(|d| d.result == "failed").unwrap();
    assert_eq!(
        failed.reason.as_deref(),
        Some("Failed: Home Assistant said: Service not found. Whether Dylan is at a computer is unknown, so it ran anyway.")
    );
}

#[tokio::test]
async fn presence_comes_from_the_watched_entities() {
    let (h, dylan, _) = ready().await;
    let (e, ha) = (&h.state.engine, &h.state.ha);
    db::set_presence_source(&e.db, dylan, Signal::Home, "person.dylan", "home")
        .await
        .unwrap();
    let fake = FakeHa::connect(&h.state);
    ha.refresh_watch().await.unwrap();
    let watch = fake
        .wait("the watch list", |o| matches!(o, Out::Watch { .. }))
        .await;
    assert_eq!(
        watch,
        Out::Watch {
            entities: vec!["person.dylan".into()]
        }
    );

    let unknown = e.presence.signal(dylan, Signal::Home).await;
    assert_eq!(unknown, None, "no state yet");
    let states = [("person.dylan".to_string(), "not_home".to_string())].into();
    handle(e, ha, In::States { states }).await;
    assert_eq!(e.presence.signal(dylan, Signal::Home).await, Some(false));
    let states = [("person.dylan".to_string(), "home".to_string())].into();
    handle(e, ha, In::States { states }).await;
    assert_eq!(e.presence.signal(dylan, Signal::Home).await, Some(true));
    assert_eq!(
        e.presence.signal(dylan, Signal::Awake).await,
        None,
        "not set up"
    );
    assert_eq!(
        e.presence.signal(dylan, Signal::AtComputer).await,
        None,
        "no computer is paired"
    );

    ha.drop_connection();
    assert_eq!(
        e.presence.signal(dylan, Signal::Home).await,
        None,
        "HA is away"
    );
}
