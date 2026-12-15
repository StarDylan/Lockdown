//! The hub's side of the desktop agents, against fake agent connections:
//! deliveries and their styles, closes, snapshots, acks, presence and pairing.

use super::ws::handle;
use super::Out;
use crate::db::{self, Device};
use crate::engine::Event;
use crate::model::{MethodKind, Signal, Urgency};
use crate::time::MINUTE;
use crate::web::tests::Hub;
use crate::web::AppState;
use lockdown_protocol::{AgentMessage, AgentPresence, HubMessage, Style};
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod pairing;

/// A connected computer: answers every `notify` with `shown` and keeps
/// everything it was sent.
#[derive(Clone)]
pub(crate) struct FakeAgent {
    pub device: Device,
    conn: u64,
    log: Arc<Mutex<Vec<HubMessage>>>,
}

impl FakeAgent {
    pub fn connect(s: &Arc<AppState>, device: &Device) -> FakeAgent {
        let (conn, mut rx) = s.agents.attach(device);
        let fake = FakeAgent {
            device: device.clone(),
            conn,
            log: Arc::default(),
        };
        let (agents, f) = (s.agents.clone(), fake.clone());
        tokio::spawn(async move {
            while let Some(Out::Msg(m)) = rx.recv().await {
                if let HubMessage::Notify { delivery, .. } = &m {
                    agents.shown(*delivery);
                }
                f.log.lock().unwrap().push(m);
            }
        });
        fake
    }
    pub fn sent(&self) -> Vec<HubMessage> {
        self.log.lock().unwrap().clone()
    }
    /// Waits up to two seconds for something matching.
    pub async fn wait(&self, what: &str, f: impl Fn(&HubMessage) -> bool) -> HubMessage {
        for _ in 0..200 {
            if let Some(m) = self.sent().into_iter().rev().find(|m| f(m)) {
                return m;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the agent was never sent {what}: {:#?}", self.sent());
    }
    pub fn disconnect(&self, h: &Hub) {
        h.state.agents.detach(&self.device.id, self.conn);
    }
    pub async fn says(&self, h: &Hub, m: AgentMessage) {
        handle(&h.state.engine, &h.state.agents, &self.device, m).await;
    }
}

/// Pairs a computer for this person and returns it with its token.
pub(crate) async fn pair(h: &Hub, person: i64, name: &str) -> (Device, String) {
    let db = &h.state.engine.db;
    let (id, token) = db::pair_device(db, person, name, Some("macos"), 0)
        .await
        .unwrap();
    h.state.agents.paired(&id, person);
    (db::device(db, &id).await.unwrap().unwrap(), token)
}

/// The phase 3 hub (a policy reaching Dylan, his iPhone) with the agents'
/// follower running, and Dylan's iPhone rule moved to 5 minutes, so his Mac
/// comes first.
async fn ready() -> (Hub, i64) {
    let (h, dylan, _iphone) = crate::ha::tests::ready().await;
    let e = h.state.engine.clone();
    tokio::spawn(super::follow(e.clone(), h.state.agents.clone()));
    for r in db::rules(&e.db, dylan, Some(Urgency::Emergency.into()))
        .await
        .unwrap()
    {
        if r.kind() == MethodKind::Push {
            let f = db::RuleFields {
                level: Urgency::Emergency.into(),
                delay_min: 5,
                contact_method_id: None,
                kind: MethodKind::Push,
                style: r.style.clone(),
                repeat_min: 0,
                conditions: vec![],
                if_unknown: Default::default(),
            };
            db::update_rule(&e.db, r.id, &f).await.unwrap();
        }
    }
    (h, dylan)
}

async fn trigger(h: &Hub, title: &str, urgency: Urgency) -> i64 {
    let ev = Event {
        urgency: Some(urgency),
        ..Event::trigger(title)
    };
    let e = &h.state.engine;
    e.ingest(&h.service, None, ev)
        .await
        .unwrap()
        .incident
        .unwrap()
}

async fn deliveries(h: &Hub, n: i64) -> Vec<(String, String, String)> {
    db::incident_deliveries(&h.state.engine.db, n)
        .await
        .unwrap()
        .into_iter()
        .map(|d| (d.label, d.result, d.reason.unwrap_or_default()))
        .collect()
}

/// Phase 4's "done when", on the hub's side: a high-urgency incident takes
/// over Dylan's Mac through his rule, and acknowledging it there stops his
/// iPhone push rule.
#[tokio::test]
async fn a_takeover_on_the_mac_and_its_ack_stops_the_iphone_rule() {
    let (h, dylan) = ready().await;
    let (mac, _) = pair(&h, dylan, "Dylan's Mac").await;
    let agent = FakeAgent::connect(&h.state, &mac);
    let n = trigger(&h, "Smoke in the kitchen", Urgency::Emergency).await;

    let notify = agent
        .wait("the takeover", |m| matches!(m, HubMessage::Notify { .. }))
        .await;
    let HubMessage::Notify {
        incident,
        style,
        sound,
        ..
    } = notify
    else {
        unreachable!()
    };
    assert_eq!((style, sound), (Style::Takeover, true));
    assert_eq!(incident.number, n);
    assert_eq!(incident.heading(), format!("Emergency · Appliances · #{n}"));
    crate::ha::tests::until("the delivery is recorded", || async {
        deliveries(&h, n).await.iter().any(|d| d.1 == "sent")
    })
    .await;
    let d = deliveries(&h, n).await;
    assert_eq!(d.len(), 1, "only the Mac so far: {d:#?}");
    assert_eq!(d[0].0, "Dylan's Mac · CODE RED takeover");
    assert_eq!(d[0].2, "Shown on Dylan's Mac.");

    agent.says(&h, AgentMessage::Ack { incident: n }).await;
    agent
        .wait("the close", |m| *m == HubMessage::Close { incident: n })
        .await;
    let i = db::incident(&h.state.engine.db, n).await.unwrap().unwrap();
    assert_eq!(i.acknowledged_by_name.as_deref(), Some("Dylan"));
    let snap = agent
        .wait("a snapshot with the ack", |m| {
            matches!(m, HubMessage::Snapshot { incidents } if incidents.iter().any(|i| i.acked_by_me))
        })
        .await;
    assert!(matches!(snap, HubMessage::Snapshot { incidents } if incidents.len() == 1));

    // Five minutes on, the iPhone rule doesn't fire.
    h.clock.advance(6 * MINUTE);
    h.state.engine.run_due().await.unwrap();
    let d = deliveries(&h, n).await;
    assert!(d.iter().all(|d| !d.0.contains("phone")), "{d:#?}");
}

#[tokio::test]
async fn a_computer_that_isnt_connected_is_recorded_and_the_phone_still_fires() {
    let (h, dylan) = ready().await;
    pair(&h, dylan, "Dylan's Mac").await;
    let n = trigger(&h, "Freezer warm", Urgency::Emergency).await;
    crate::ha::tests::until("the Mac's delivery", || async {
        !deliveries(&h, n).await.is_empty()
    })
    .await;
    let d = deliveries(&h, n).await;
    assert_eq!(d[0].1, "not_connected");
    assert_eq!(d[0].2, "Not sent: Dylan's Mac isn't connected.");
    h.clock.advance(5 * MINUTE);
    h.state.engine.run_due().await.unwrap();
    let d = deliveries(&h, n).await;
    assert!(d.iter().any(|d| d.0.contains("iPhone")), "{d:#?}");
}

#[tokio::test]
async fn low_urgency_is_a_banner_and_resolving_from_the_agent_closes_it() {
    let (h, dylan) = ready().await;
    let (mac, _) = pair(&h, dylan, "Dylan's Mac").await;
    let agent = FakeAgent::connect(&h.state, &mac);
    let n = trigger(&h, "Washer done", Urgency::Low).await;
    let m = agent
        .wait("the banner", |m| matches!(m, HubMessage::Notify { .. }))
        .await;
    assert!(matches!(
        m,
        HubMessage::Notify {
            style: Style::Banner,
            sound: false,
            ..
        }
    ));
    agent.says(&h, AgentMessage::Resolve { incident: n }).await;
    agent
        .wait("the close", |m| *m == HubMessage::Close { incident: n })
        .await;
    agent
        .wait(
            "an empty list",
            |m| matches!(m, HubMessage::Snapshot { incidents } if incidents.is_empty()),
        )
        .await;
    let log = crate::ha::tests::timeline(&h, n).await;
    assert!(
        log.iter().any(|t| t.contains("Resolved by Dylan")),
        "{log:#?}"
    );
}

#[tokio::test]
async fn at_a_computer_comes_from_the_agents() {
    let (h, dylan) = ready().await;
    let p = &h.state.engine.presence;
    assert_eq!(p.signal(dylan, Signal::AtComputer).await, None);
    let (mac, _) = pair(&h, dylan, "Dylan's Mac").await;
    assert_eq!(p.signal(dylan, Signal::AtComputer).await, Some(false));
    let agent = FakeAgent::connect(&h.state, &mac);
    assert_eq!(p.signal(dylan, Signal::AtComputer).await, Some(false));
    let presence = AgentPresence { in_use: true };
    agent.says(&h, AgentMessage::Presence { presence }).await;
    assert_eq!(p.signal(dylan, Signal::AtComputer).await, Some(true));
    agent.disconnect(&h);
    assert_eq!(p.signal(dylan, Signal::AtComputer).await, Some(false));
    h.state.agents.unpaired(&mac.id);
    assert_eq!(p.signal(dylan, Signal::AtComputer).await, None);
}

/// V59: a source resolving it closes the banner, then Dylan's Resolved rule
/// shows a banner for the resolved incident, which the agent shows green.
#[tokio::test]
async fn a_source_resolving_closes_the_alert_then_says_it_resolved() {
    let (h, dylan) = ready().await;
    let (mac, _) = pair(&h, dylan, "Dylan's Mac").await;
    let agent = FakeAgent::connect(&h.state, &mac);
    let n = trigger(&h, "Washer done", Urgency::Low).await;
    agent
        .wait("the banner", |m| matches!(m, HubMessage::Notify { .. }))
        .await;
    let script = crate::engine::Actor::Source("Script".into());
    h.state.engine.resolve(&[n], &script, "").await.unwrap();
    agent
        .wait("the resolved banner", |m| {
            matches!(m, HubMessage::Notify { incident, style: Style::Banner, sound: false, .. }
                if incident.status == lockdown_protocol::IncidentStatus::Resolved)
        })
        .await;
    let sent = agent.sent();
    let close = sent
        .iter()
        .position(|m| *m == HubMessage::Close { incident: n });
    let told = sent
        .iter()
        .rposition(|m| matches!(m, HubMessage::Notify { .. }));
    assert!(close < told, "closed first: {sent:#?}");
    crate::ha::tests::until("the delivery is recorded", || async {
        deliveries(&h, n)
            .await
            .iter()
            .filter(|d| d.1 == "sent")
            .count()
            == 2
    })
    .await;
}
