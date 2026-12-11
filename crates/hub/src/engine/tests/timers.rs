//! Timers: escalation and its repeats, trigger delay, ack timeout, snooze,
//! auto-resolve, and maintenance windows (notifications.md).

use super::support::L;
use super::*;
use crate::model::MethodKind;

/// Dylan and Sam, each with one phone rule, on a two-layer policy.
async fn two_layers(repeat: i64) -> (World, i64, i64) {
    let mut w = world().await;
    let dylan = w.dylan_id();
    w.clear_rules(dylan).await;
    let sam = w.person("Sam").await.id;
    for (p, name) in [(dylan, "Dylan's phone"), (sam, "Sam's phone")] {
        let m = w.method(p, MethodKind::Push, name).await;
        w.rule(p, Urgency::Emergency, 0, m, "critical", 0, "").await;
    }
    let layers = vec![L(10, false, vec![dylan]), L(5, false, vec![sam])];
    w.policy("Home", layers, repeat).await;
    (w, dylan, sam)
}

#[tokio::test]
async fn escalation_repeats_from_layer_one_then_stops() {
    let (w, _, _) = two_layers(1).await;
    let n = w.send(Event::trigger("Smoke")).await.incident.unwrap();
    w.tick(0).await;
    assert_eq!(w.sent(), ["Dylan's phone"]);
    w.tick(10).await;
    assert_eq!(w.sent(), ["Sam's phone"]);
    w.tick(5).await;
    assert_eq!(w.sent(), ["Dylan's phone"]);
    assert!(w
        .story(n)
        .await
        .contains(&"Notifying Dylan again: layer 1 of Home".to_string()));
    w.tick(10).await;
    assert_eq!(w.sent(), ["Sam's phone"]);
    // Out of repeats: it stays triggered and assigned, and goes quiet.
    w.tick(60).await;
    assert!(w.sent().is_empty());
    let i = w.incident(n).await;
    assert_eq!(
        (i.status(), i.next_escalation_at),
        (Status::Triggered, None)
    );
    assert_eq!(w.assigned(n).await, ["Dylan", "Sam"]);
}

#[tokio::test]
async fn unacknowledging_restarts_rules_and_escalation_where_it_was() {
    let (w, _, _) = two_layers(0).await;
    let n = w.send(Event::trigger("Smoke")).await.incident.unwrap();
    w.tick(0).await;
    w.engine.acknowledge(&[n], &w.dylan, "").await.unwrap();
    w.out.clear();
    w.tick(30).await;
    assert!(w.sent().is_empty());
    w.engine.unacknowledge(&[n], &w.dylan, "").await.unwrap();
    w.tick(0).await;
    assert_eq!(w.sent(), ["Dylan's phone"]);
    w.tick(10).await;
    assert_eq!(w.sent(), ["Sam's phone"]);
}

#[tokio::test]
async fn an_incident_that_resolves_during_the_trigger_delay_tells_nobody() {
    let (mut w, _, _) = two_layers(0).await;
    w.edit_service(|s| s.trigger_delay_min = 5).await;
    let n = w.send(keyed("Power blip", "ups")).await.incident.unwrap();
    w.tick(2).await;
    w.send(action(Action::Resolve, "ups")).await;
    w.tick(10).await;
    assert!(w.sent().is_empty());
    assert_eq!(w.incident(n).await.status(), Status::Resolved);
}

#[tokio::test]
async fn the_ack_timeout_puts_it_back_to_triggered() {
    let (mut w, _, _) = two_layers(0).await;
    w.edit_service(|s| s.ack_timeout_min = 30).await;
    let n = w.send(Event::trigger("Smoke")).await.incident.unwrap();
    w.tick(0).await;
    w.engine.acknowledge(&[n], &w.dylan, "").await.unwrap();
    w.out.clear();
    w.tick(29).await;
    assert_eq!(w.incident(n).await.status(), Status::Acknowledged);
    w.tick(1).await;
    assert_eq!(w.incident(n).await.status(), Status::Triggered);
    assert_eq!(w.sent(), ["Dylan's phone"]);
}

#[tokio::test]
async fn a_snooze_ends_by_triggering_again() {
    let (w, _, _) = two_layers(0).await;
    let n = w.send(Event::trigger("Smoke")).await.incident.unwrap();
    w.tick(0).await;
    assert_eq!(w.engine.snooze(&[n], &w.dylan, 60, "").await.unwrap(), 0);
    w.engine.acknowledge(&[n], &w.dylan, "").await.unwrap();
    assert_eq!(
        w.engine
            .snooze(&[n], &w.dylan, 60, "Back after dinner")
            .await
            .unwrap(),
        1
    );
    assert!(w.incident(n).await.snoozed_until.is_some());
    w.out.clear();
    w.tick(59).await;
    assert!(w.sent().is_empty());
    w.tick(1).await;
    assert_eq!(w.sent(), ["Dylan's phone"]);
    assert!(w
        .story(n)
        .await
        .contains(&"Snooze ended: back to triggered".to_string()));
}

#[tokio::test]
async fn auto_resolve_waits_for_events_to_stop() {
    let mut w = world().await;
    w.edit_service(|s| s.auto_resolve_min = 30).await;
    let n = w.send(keyed("CPU hot", "cpu")).await.incident.unwrap();
    w.tick(20).await;
    w.send(keyed("CPU hot", "cpu")).await;
    w.tick(20).await;
    assert_eq!(w.incident(n).await.status(), Status::Triggered);
    w.tick(10).await;
    assert_eq!(w.incident(n).await.status(), Status::Resolved);
    assert!(w
        .story(n)
        .await
        .contains(&"Resolved automatically: no new events for 30 minutes".to_string()));
}

#[tokio::test]
async fn maintenance_suppresses_new_alerts_but_not_updates() {
    let w = world().await;
    let open = w.send(keyed("Disk 85%", "disk")).await.incident.unwrap();
    let now = w.engine.now();
    let db = &w.engine.db;
    let f = db::WindowFields {
        description: "Upgrading".into(),
        start: now,
        end: now + 60 * MINUTE,
        everything: false,
        services: vec![w.service.id],
    };
    let win = db::create_window(db, &f, None, now).await.unwrap();
    let r = w.send(keyed("Router down", "router")).await;
    assert_eq!((r.result, r.incident), (Outcome::Suppressed, None));
    assert_eq!(
        w.send(keyed("Disk 90%", "disk")).await.result,
        Outcome::Updated
    );
    w.send(action(Action::Resolve, "disk")).await;
    assert_eq!(w.incident(open).await.status(), Status::Resolved);
    let s = db::suppressed_alerts(db, win, 10).await.unwrap();
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].title, "Router down");
    w.tick(60).await;
    assert_eq!(
        w.send(keyed("Router down", "router")).await.result,
        Outcome::Created
    );
}

#[tokio::test]
async fn an_everything_window_covers_every_service() {
    let w = world().await;
    let now = w.engine.now();
    let f = db::WindowFields {
        description: String::new(),
        start: now + 10 * MINUTE,
        end: now + 70 * MINUTE,
        everything: true,
        services: vec![],
    };
    db::create_window(&w.engine.db, &f, None, now)
        .await
        .unwrap();
    let r = w.send(keyed("Before it starts", "a")).await;
    assert_eq!(r.result, Outcome::Created);
    w.tick(10).await;
    let r = w.send(keyed("Router down", "b")).await;
    assert_eq!(r.result, Outcome::Suppressed);
}
