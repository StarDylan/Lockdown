//! Presence conditions on policy layers and rules, and waiting for presence
//! that's unknown (notifications.md, V58).

use super::support::L;
use super::*;
use crate::model::{MethodKind, Signal};

/// Dylan and Sam, each with an emergency push, on a policy whose first
/// layer is Everyone. Returns (world, Dylan, Sam, policy).
async fn household() -> (World, i64, i64, i64) {
    let mut w = world().await;
    let dylan = w.dylan_id();
    w.clear_rules(dylan).await;
    let sam = w.person("Sam").await.id;
    let iphone = w.method(dylan, MethodKind::Push, "iPhone").await;
    let sams = w.method(sam, MethodKind::Push, "Sam's iPhone").await;
    let high = Urgency::Emergency;
    w.rule(dylan, high, 0, iphone, "critical", 0, "").await;
    w.rule(sam, high, 0, sams, "critical", 0, "").await;
    let layers = vec![L(10, true, vec![]), L(10, false, vec![dylan])];
    let policy = w.policy("House", layers, 0).await;
    (w, dylan, sam, policy)
}

async fn trigger(w: &World) -> i64 {
    let n = w.send(Event::trigger("Water leak")).await.incident.unwrap();
    w.tick(0).await;
    n
}

#[tokio::test]
async fn a_layer_assigns_only_the_people_who_match() {
    let (w, dylan, sam, policy) = household().await;
    w.only_if(policy, 0, "home", false).await;
    w.out.set(dylan, Signal::Home, true);
    w.out.set(sam, Signal::Home, false);
    let n = trigger(&w).await;
    assert_eq!(w.assigned(n).await, ["Dylan"]);
    assert_eq!(w.sent(), ["iPhone"]);
    let story = w.story(n).await;
    assert!(story.contains(&"Assigned to Dylan by layer 1 of House — Dylan is home.".into()));
    assert!(story.contains(&"Didn't assign Sam on layer 1 of House — Sam isn't home.".into()));
}

#[tokio::test]
async fn unknown_presence_assigns_anyway_when_set_to() {
    let (w, dylan, _sam, policy) = household().await;
    w.only_if(policy, 0, "home", false).await;
    w.out.set(dylan, Signal::Home, true);
    let n = trigger(&w).await;
    assert_eq!(w.assigned(n).await, ["Dylan", "Sam"]);
    let story = w.story(n).await;
    assert!(story.contains(
        &"Assigned to Sam by layer 1 of House — Whether Sam is home is unknown, so they were assigned anyway.".into()
    ), "{story:#?}");
}

#[tokio::test]
async fn a_layer_waits_for_unknown_presence_then_assigns() {
    let (w, dylan, sam, policy) = household().await;
    w.only_if(policy, 0, "home", true).await;
    w.out.set(dylan, Signal::Home, true);
    let n = trigger(&w).await;
    assert_eq!(w.assigned(n).await, ["Dylan"]);
    assert_eq!(w.sent(), ["iPhone"]);
    w.tick(3).await;
    assert_eq!(w.sent(), Vec::<String>::new());
    // Home Assistant reports Sam: home. The next pass assigns Sam.
    w.out.set(sam, Signal::Home, true);
    w.tick(0).await;
    assert_eq!(w.assigned(n).await, ["Dylan", "Sam"]);
    assert_eq!(w.sent(), ["Sam's iPhone"]);
    let story = w.story(n).await;
    assert!(story.contains(&"Waiting to assign Sam on layer 1 of House — Whether Sam is home is unknown. They'll be assigned once it's known, if the incident is still triggered.".into()), "{story:#?}");
    assert!(story.contains(&"Assigned to Sam by layer 1 of House — Sam is home. Held 3 minutes until Sam's presence was known.".into()), "{story:#?}");
}

#[tokio::test]
async fn a_held_person_whose_presence_turns_out_false_is_skipped() {
    let (w, dylan, sam, policy) = household().await;
    w.only_if(policy, 0, "home", true).await;
    w.out.set(dylan, Signal::Home, true);
    let n = trigger(&w).await;
    w.sent();
    w.out.set(sam, Signal::Home, false);
    w.tick(1).await;
    assert_eq!(w.assigned(n).await, ["Dylan"]);
    assert_eq!(w.sent(), Vec::<String>::new());
    let story = w.story(n).await;
    assert!(story.contains(&"Didn't assign Sam on layer 1 of House — Sam isn't home. Held 1 minute until Sam's presence was known.".into()), "{story:#?}");
}

#[tokio::test]
async fn a_layer_nobody_matches_still_waits_out_its_delay() {
    let (w, dylan, sam, policy) = household().await;
    w.only_if(policy, 0, "home", false).await;
    w.out.set(dylan, Signal::Home, false);
    w.out.set(sam, Signal::Home, false);
    let n = trigger(&w).await;
    assert!(w.assigned(n).await.is_empty());
    w.tick(9).await;
    assert!(w.assigned(n).await.is_empty());
    w.tick(1).await;
    assert_eq!(w.assigned(n).await, ["Dylan"]);
    assert_eq!(w.sent(), ["iPhone"]);
}

#[tokio::test]
async fn acknowledging_lets_go_of_who_was_held() {
    let (w, dylan, sam, policy) = household().await;
    w.only_if(policy, 0, "home", true).await;
    w.out.set(dylan, Signal::Home, true);
    let n = trigger(&w).await;
    w.engine.acknowledge(&[n], &w.dylan, "").await.unwrap();
    w.sent();
    w.out.set(sam, Signal::Home, true);
    w.tick(1).await;
    assert_eq!(w.assigned(n).await, ["Dylan"]);
    assert_eq!(w.sent(), Vec::<String>::new());
}

#[tokio::test]
async fn a_rule_waits_for_unknown_presence_then_runs_once() {
    let mut w = world().await;
    let dylan = w.dylan_id();
    w.clear_rules(dylan).await;
    let tv = w.method(dylan, MethodKind::Notify, "Living room TV").await;
    w.rule(dylan, Urgency::Emergency, 0, tv, "message", 2, "home")
        .await;
    w.rules_wait(dylan).await;
    w.policy("Solo", vec![L(30, false, vec![dylan])], 0).await;
    let n = trigger(&w).await;
    assert_eq!(w.sent(), Vec::<String>::new());
    // The repeat comes round while it's still unknown: still one hold.
    w.tick(2).await;
    assert_eq!(w.sent(), Vec::<String>::new());
    w.out.set(dylan, Signal::Home, true);
    w.tick(1).await;
    assert_eq!(w.sent(), ["Living room TV"]);
    // Then it repeats as usual.
    w.tick(1).await;
    assert_eq!(w.sent(), ["Living room TV"]);
    let story = w.story(n).await;
    let waiting: Vec<&String> = story.iter().filter(|l| l.starts_with("Waiting")).collect();
    assert_eq!(waiting, [&"Waiting to notify Dylan by Living room TV — Whether Dylan is home is unknown. The rule runs once it's known, if the incident is still triggered. Rule: Emergency incidents, immediately, every 2 min until acknowledged, only if home (waiting if unknown).".to_string()]);
    assert!(story.contains(&"Notified Dylan by Living room TV — Delivered. Held 3 minutes until Dylan's presence was known. Rule: Emergency incidents, immediately, every 2 min until acknowledged, only if home (waiting if unknown).".into()), "{story:#?}");
}
