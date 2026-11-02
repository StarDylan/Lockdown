//! The safety rules (`docs/routing.md` § Safety rules) and level behaviour.

use super::*;
use crate::engine::{Action, Actor, ClearReason};
use crate::notify::PushKind;
use crate::presence::Field;
use crate::time::MINUTE;
use lockdown_protocol::Level;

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
