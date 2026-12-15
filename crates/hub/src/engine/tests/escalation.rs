//! Escalation and notification rules (notifications.md), starting with the
//! freezer story from the mockup's incident page.

use super::support::L;
use super::*;
use crate::engine::outside::NoticeEvent;
use crate::model::{MethodKind, Signal};

/// The mockup's #1041: Grafana reports the freezer warm, Home Assistant adds
/// the door alert, Dylan is told on his Mac, by the kitchen lights and then
/// on his iPhone, nobody acknowledges, Sam is added, and Sam acknowledges.
#[tokio::test]
async fn the_freezer_story() {
    let mut w = world_with(10).await;
    w.edit_service(|s| s.trigger_delay_min = 4).await;
    let dylan = w.dylan_id();
    w.clear_rules(dylan).await;
    let sam = w.person("Sam").await.id;
    let mac = w.method(dylan, MethodKind::Desktop, "Mac").await;
    let lights = w
        .method(dylan, MethodKind::Script, "Flash kitchen lights red")
        .await;
    let iphone = w.method(dylan, MethodKind::Push, "iPhone").await;
    let sams = w.method(sam, MethodKind::Push, "Sam's iPhone").await;
    let high = Urgency::Emergency;
    w.rule(dylan, high, 0, mac, "popup", 0, "at_computer").await;
    w.rule(dylan, high, 0, lights, "run", 0, "home").await;
    w.rule(dylan, high, 5, iphone, "critical", 0, "").await;
    w.rule(sam, high, 0, sams, "critical", 0, "").await;
    w.out.set(dylan, Signal::AtComputer, true);
    w.out.set(dylan, Signal::Home, true);
    let layers = vec![
        L(10, false, vec![dylan]),
        L(10, false, vec![sam]),
        L(10, true, vec![]),
    ];
    w.policy("Appliances escalation", layers, 0).await;

    // 9:28 PM: Grafana. The trigger delay holds notifications for 4 minutes.
    let ev = Event {
        severity: Some(Severity::Critical),
        ..keyed("Kitchen freezer above -10 °F", "grafana:freezer-temp")
    };
    let n = w.send(ev).await.incident.unwrap();
    w.tick(0).await;
    assert!(w.assigned(n).await.is_empty());
    // 9:31 PM: Home Assistant's door alert joins the incident.
    w.tick(3).await;
    let r = w
        .send(keyed("Freezer door open for 4 minutes", "ha:freezer-door"))
        .await;
    assert_eq!((r.result, r.incident), (Outcome::Grouped, Some(n)));
    // 9:32 PM: Dylan is assigned; the Mac and the lights go off at once.
    w.tick(1).await;
    assert_eq!(w.assigned(n).await, ["Dylan"]);
    assert_eq!(w.sent(), ["Mac", "Flash kitchen lights red"]);
    // 9:37 PM: his iPhone, five minutes after he was assigned.
    w.tick(5).await;
    assert_eq!(w.sent(), ["iPhone"]);
    // 9:42 PM: nobody acknowledged, so layer 2 adds Sam (V14).
    w.tick(5).await;
    assert_eq!(w.assigned(n).await, ["Dylan", "Sam"]);
    assert_eq!(w.sent(), ["Sam's iPhone"]);
    let i = w.incident(n).await;
    assert_eq!(
        (i.layer, i.next_escalation_at),
        (1, Some(w.engine.now() + 10 * MINUTE))
    );
    // 9:45 PM: Sam acknowledges and becomes the only assignee. Everything
    // that was told hears about it, and layer 3 never comes.
    w.tick(3).await;
    let sam_actor = Actor::Person(db::person(&w.engine.db, sam).await.unwrap().unwrap());
    w.engine.acknowledge(&[n], &sam_actor, "").await.unwrap();
    assert_eq!(w.assigned(n).await, ["Sam"]);
    let told = w.out.log();
    assert_eq!(told.len(), 4);
    assert!(told.iter().all(|(_, e, _)| *e == NoticeEvent::Acknowledged));
    w.out.clear();
    w.tick(60).await;
    assert!(w.sent().is_empty());
    assert_eq!(w.assigned(n).await, ["Sam"]);

    let story = w.story(n).await;
    let expect = [
        "Triggered by API on Appliances — Severity critical → Emergency.",
        "Alert added from API: Freezer door open for 4 minutes — The service's default urgency: Emergency.",
        "Assigned to Dylan by layer 1 of Appliances escalation",
        "Notified Dylan by Mac · popup — Delivered. Rule: Emergency incidents, immediately, only if at a computer.",
        "Notified Dylan by Script: Flash kitchen lights red — Delivered. Rule: Emergency incidents, immediately, only if home.",
        "Notified Dylan by iPhone · critical push — Delivered. Rule: Emergency incidents, after 5 minutes.",
        "Escalated to layer 2 — Nobody acknowledged within 10 minutes of reaching layer 1.",
        "Assigned to Sam by layer 2 of Appliances escalation",
        "Notified Sam by Sam's iPhone · critical push — Delivered. Rule: Emergency incidents, immediately.",
        "Acknowledged by Sam",
    ];
    assert_eq!(story, expect);
}

#[tokio::test]
async fn a_false_condition_skips_the_rule_and_an_unknown_one_runs_it() {
    let mut w = world().await;
    let dylan = w.dylan_id();
    w.clear_rules(dylan).await;
    let mac = w.method(dylan, MethodKind::Desktop, "Mac").await;
    let tv = w.method(dylan, MethodKind::Notify, "Living room TV").await;
    w.rule(
        dylan,
        Urgency::Emergency,
        0,
        mac,
        "banner",
        0,
        "at_computer",
    )
    .await;
    w.rule(dylan, Urgency::Emergency, 0, tv, "message", 0, "home")
        .await;
    w.out.set(dylan, Signal::AtComputer, false);
    w.policy("Solo", vec![L(10, false, vec![dylan])], 0).await;
    let n = w
        .send(Event::trigger("Washer done"))
        .await
        .incident
        .unwrap();
    w.tick(0).await;
    assert_eq!(w.sent(), ["Living room TV"]);
    let story = w.story(n).await;
    assert!(story.contains(&"Skipped notifying Dylan by Mac · banner — Dylan isn't at a computer. Rule: Emergency incidents, immediately, only if at a computer.".to_string()), "{story:#?}");
    assert!(story.contains(&"Notified Dylan by Living room TV — Delivered. Whether Dylan is home is unknown, so it ran anyway. Rule: Emergency incidents, immediately, only if home.".to_string()), "{story:#?}");
}

#[tokio::test]
async fn new_people_get_the_default_rules() {
    let mut w = world().await;
    let dylan = w.dylan_id();
    let rules = db::rules(&w.engine.db, dylan, None).await.unwrap();
    let labels: Vec<String> = rules
        .iter()
        .map(|r| format!("{} {}", r.urgency, r.method_label()))
        .collect();
    assert_eq!(
        labels,
        [
            "emergency Every desktop · CODE RED takeover",
            "emergency Every phone · critical push",
            "low Every desktop · banner",
            "low Every phone · quiet push",
            "resolved Every desktop · banner",
            "resolved Every phone · quiet push",
            "urgent Every desktop · popup",
            "urgent Every phone · time-sensitive push",
        ]
    );
    // With no contact methods yet, the timeline says why nothing was sent;
    // once a phone exists, "every phone" reaches it.
    w.policy("Solo", vec![L(10, false, vec![dylan])], 0).await;
    let n = w.send(Event::trigger("Smoke")).await.incident.unwrap();
    w.tick(0).await;
    assert!(w
        .story(n)
        .await
        .iter()
        .any(|l| l.contains("Dylan has no desktop contact methods yet")));
    w.method(dylan, MethodKind::Push, "iPhone").await;
    w.send(Event::trigger("Smoke again")).await;
    w.tick(0).await;
    assert_eq!(w.sent(), ["iPhone"]);
}

#[tokio::test]
async fn a_rule_repeats_until_acknowledged() {
    let mut w = world().await;
    let dylan = w.dylan_id();
    w.clear_rules(dylan).await;
    let phone = w.method(dylan, MethodKind::Push, "iPhone").await;
    w.rule(dylan, Urgency::Emergency, 0, phone, "critical", 5, "")
        .await;
    w.policy("Solo", vec![L(30, false, vec![dylan])], 0).await;
    let n = w.send(Event::trigger("Water leak")).await.incident.unwrap();
    w.tick(0).await;
    w.tick(5).await;
    w.tick(5).await;
    assert_eq!(w.sent().len(), 3);
    w.engine.acknowledge(&[n], &w.dylan, "").await.unwrap();
    w.out.clear();
    w.tick(30).await;
    assert!(w.sent().is_empty());
}

#[tokio::test]
async fn failures_and_missing_connections_are_logged() {
    let mut w = world().await;
    let dylan = w.dylan_id();
    w.clear_rules(dylan).await;
    let phone = w.method(dylan, MethodKind::Push, "iPhone").await;
    w.rule(dylan, Urgency::Emergency, 0, phone, "critical", 0, "")
        .await;
    w.out.failing.lock().unwrap().push("iPhone".into());
    w.policy("Solo", vec![L(30, false, vec![dylan])], 0).await;
    let n = w.send(Event::trigger("Water leak")).await.incident.unwrap();
    w.tick(0).await;
    let d = db::incident_deliveries(&w.engine.db, n).await.unwrap();
    assert_eq!(
        (d[0].result.as_str(), d[0].label.as_str()),
        ("failed", "iPhone · critical push")
    );
    assert!(w
        .story(n)
        .await
        .iter()
        .any(|l| l.starts_with("Couldn't notify Dylan by iPhone")));
}

#[tokio::test]
async fn a_service_with_no_policy_assigns_nobody() {
    let w = world().await;
    let n = w
        .send(Event::trigger("Washer done"))
        .await
        .incident
        .unwrap();
    w.tick(0).await;
    assert!(w.assigned(n).await.is_empty());
    assert!(w
        .story(n)
        .await
        .contains(&"Nobody assigned: the service has no escalation policy".to_string()));
}

#[tokio::test]
async fn the_severity_mapping_is_fixed() {
    let w = world().await;
    for (sev, want) in [
        (Severity::Critical, Urgency::Emergency),
        (Severity::Error, Urgency::Urgent),
        (Severity::Warning, Urgency::Low),
        (Severity::Info, Urgency::Low),
    ] {
        let ev = Event {
            severity: Some(sev),
            ..Event::trigger("Disk 85%")
        };
        assert_eq!(w.send(ev).await.urgency, Some(want));
    }
}
