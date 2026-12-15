//! Resolved rules: who is told when an incident resolves, and how (V59).

use super::support::L;
use super::*;
use crate::engine::NoticeEvent;
use crate::model::{Level, MethodKind, Signal};

/// Dylan and Sam on one layer, each with an Emergency phone rule and a
/// Resolved rule to the same phone.
async fn both_told() -> (World, i64, i64) {
    let mut w = world().await;
    let dylan = w.dylan_id();
    w.clear_rules(dylan).await;
    let sam = w.person("Sam").await.id;
    for (p, name) in [(dylan, "Dylan's phone"), (sam, "Sam's phone")] {
        let m = w.method(p, MethodKind::Push, name).await;
        w.rule(p, Urgency::Emergency, 0, m, "critical", 0, "").await;
        w.rule(p, Level::Resolved, 0, m, "quiet", 0, "").await;
    }
    w.policy("Home", vec![L(10, false, vec![dylan, sam])], 0)
        .await;
    (w, dylan, sam)
}

/// The resolved notices sent so far, as (method, incident).
fn told(w: &World) -> Vec<(String, i64)> {
    w.out
        .log()
        .into_iter()
        .filter(|(_, e, _)| *e == NoticeEvent::ResolvedNotice)
        .map(|(m, _, n)| (m, n))
        .collect()
}

#[tokio::test]
async fn a_source_resolving_tells_everyone_who_was_assigned() {
    let (w, _, _) = both_told().await;
    let n = w.send(keyed("Leak", "leak")).await.incident.unwrap();
    w.tick(0).await;
    w.out.clear();
    w.send(action(Action::Resolve, "leak")).await;
    assert_eq!(
        told(&w),
        [
            ("Dylan's phone".to_string(), n),
            ("Sam's phone".to_string(), n)
        ]
    );
    let story = w.story(n).await;
    assert!(story
        .iter()
        .any(|l| l.starts_with("Notified Sam by Sam's phone")
            && l.contains("Rule: Resolved incidents.")));
    // Its pushes were cleared first, then the resolved one sent.
    let events: Vec<_> = w.out.log().into_iter().map(|(_, e, _)| e).collect();
    assert_eq!(
        events,
        [
            NoticeEvent::Resolved,
            NoticeEvent::Resolved,
            NoticeEvent::ResolvedNotice,
            NoticeEvent::ResolvedNotice
        ]
    );
}

#[tokio::test]
async fn whoever_resolves_it_isnt_told_but_people_who_were_notified_are() {
    let (w, _, _) = both_told().await;
    let n = w.send(Event::trigger("Leak")).await.incident.unwrap();
    w.tick(0).await;
    // Dylan acknowledges, so Sam is no longer assigned, but was notified.
    w.engine.acknowledge(&[n], &w.dylan, "").await.unwrap();
    assert_eq!(w.assigned(n).await, ["Dylan"]);
    w.out.clear();
    w.engine.resolve(&[n], &w.dylan, "").await.unwrap();
    assert_eq!(told(&w), [("Sam's phone".to_string(), n)]);
}

#[tokio::test]
async fn auto_resolve_tells_people_too() {
    let (mut w, _, _) = both_told().await;
    w.edit_service(|s| s.auto_resolve_min = 30).await;
    let n = w.send(keyed("Leak", "leak")).await.incident.unwrap();
    w.tick(0).await;
    w.out.clear();
    w.tick(30).await;
    assert_eq!(w.incident(n).await.status(), Status::Resolved);
    assert_eq!(told(&w).len(), 2);
}

#[tokio::test]
async fn nobody_is_told_about_an_incident_nobody_heard_of() {
    let (mut w, _, _) = both_told().await;
    w.edit_service(|s| s.trigger_delay_min = 5).await;
    w.send(keyed("Leak", "leak")).await;
    w.tick(1).await;
    w.send(action(Action::Resolve, "leak")).await;
    w.tick(10).await;
    assert!(w.out.log().is_empty());
}

#[tokio::test]
async fn resolved_rules_check_presence_and_dont_wait() {
    let (w, dylan, sam) = both_told().await;
    w.clear_rules(sam).await;
    let m = w.method(sam, MethodKind::Push, "Sam's tablet").await;
    w.rule(sam, Urgency::Emergency, 0, m, "critical", 0, "")
        .await;
    w.rule(sam, Level::Resolved, 0, m, "quiet", 0, "home").await;
    w.rule(sam, Level::Resolved, 0, m, "quiet", 0, "awake")
        .await;
    w.rules_wait(sam).await;
    w.out.set(sam, Signal::Home, false);
    let n = w.send(Event::trigger("Leak")).await.incident.unwrap();
    w.tick(0).await;
    w.out.clear();
    w.engine
        .resolve(&[n], &Actor::Source("Script".into()), "")
        .await
        .unwrap();
    assert_eq!(told(&w), [("Dylan's phone".to_string(), n)]);
    let story = w.story(n).await;
    assert!(story
        .iter()
        .any(|l| l.starts_with("Skipped notifying Sam") && l.contains("Sam isn't home")));
    assert!(story.iter().any(|l| l.contains("nothing to wait for")));
    let _ = dylan;
}

#[tokio::test]
async fn a_merged_incident_tells_nobody() {
    let (w, _, _) = both_told().await;
    let a = w.send(keyed("Leak", "a")).await.incident.unwrap();
    let b = w.send(keyed("Leak again", "b")).await.incident.unwrap();
    w.tick(0).await;
    w.out.clear();
    w.engine.merge(&[a, b], &w.dylan, "").await.unwrap();
    assert!(told(&w).is_empty());
}
