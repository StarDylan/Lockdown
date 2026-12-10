//! Reassign, Escalate and Merge (model.md).

use super::support::L;
use super::*;
use crate::engine::AssignTo;
use crate::model::MethodKind;

#[tokio::test]
async fn reassigning_replaces_the_assignees_and_triggers_again() {
    let mut w = world().await;
    let dylan = w.dylan_id();
    w.clear_rules(dylan).await;
    let sam = w.person("Sam").await.id;
    let phone = w.method(sam, MethodKind::Push, "Sam's phone").await;
    w.rule(sam, Urgency::High, 0, phone, "critical", 0, "")
        .await;
    w.policy("Solo", vec![L(10, false, vec![dylan])], 0).await;
    let n = w.send(Event::trigger("Smoke")).await.incident.unwrap();
    w.tick(0).await;
    w.engine.acknowledge(&[n], &w.dylan, "").await.unwrap();
    w.engine
        .reassign(&[n], &w.dylan, AssignTo::Person(sam), "Sam's home")
        .await
        .unwrap();
    w.tick(0).await;
    assert_eq!(w.assigned(n).await, ["Sam"]);
    assert_eq!(w.sent(), ["Sam's phone"]);
    let i = w.incident(n).await;
    assert_eq!((i.status(), i.policy_id), (Status::Triggered, None));
    // Reassigning to a policy starts it from layer 1.
    let other = w.policy("Other", vec![L(10, false, vec![dylan])], 0).await;
    w.engine
        .reassign(&[n], &w.dylan, AssignTo::Policy(other), "")
        .await
        .unwrap();
    assert_eq!(w.assigned(n).await, ["Dylan"]);
    assert_eq!(w.incident(n).await.policy_name.as_deref(), Some("Other"));
}

#[tokio::test]
async fn escalate_reaches_the_next_layer_now() {
    let mut w = world().await;
    let dylan = w.dylan_id();
    let sam = w.person("Sam").await.id;
    w.policy(
        "Home",
        vec![L(30, false, vec![dylan]), L(30, false, vec![sam])],
        0,
    )
    .await;
    let n = w.send(Event::trigger("Smoke")).await.incident.unwrap();
    w.tick(0).await;
    w.engine.escalate(&[n], &w.dylan, "").await.unwrap();
    assert_eq!(w.assigned(n).await, ["Dylan", "Sam"]);
    assert!(w
        .story(n)
        .await
        .contains(&"Escalated to layer 2 by Dylan".to_string()));
    // There's no layer 3.
    assert!(w.engine.escalate(&[n], &w.dylan, "").await.is_err());
}

#[tokio::test]
async fn merging_moves_the_alerts_and_resolves_the_others() {
    let w = world().await;
    let a = w
        .send(keyed("Freezer warm", "temp"))
        .await
        .incident
        .unwrap();
    let ev = Event {
        severity: Some(Severity::Critical),
        ..keyed("Freezer door open", "door")
    };
    let b = w.send(ev).await.incident.unwrap();
    let merged = w
        .engine
        .merge(&[a, b], &w.dylan, "Same freezer")
        .await
        .unwrap();
    assert_eq!(merged, 1);
    let (ia, ib) = (w.incident(a).await, w.incident(b).await);
    assert_eq!((ia.alert_count, ia.priority()), (2, Some(Priority(2))));
    assert_eq!((ib.status(), ib.merged_into), (Status::Resolved, Some(a)));
    assert_eq!(ia.last_note.as_deref(), Some("Same freezer"));
    // The moved alert still dedups into the surviving incident.
    let r = w.send(action(Action::Resolve, "door")).await;
    assert_eq!(r.incident, Some(a));
}
