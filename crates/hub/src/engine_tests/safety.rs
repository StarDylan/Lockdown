//! The safety rules (`docs/routing.md` § Safety rules) and level behaviour.

use super::*;
use crate::engine::{Action, Actor, ClearReason};
use lockdown_protocol::Level;

#[tokio::test]
async fn safety_1_a_layer_that_reaches_nobody_goes_to_everyone() {
    let w = world().await;
    // `personal` without a `person` label reaches nobody by itself.
    let id = w
        .fire(&[
            ("alertname", "Leak"),
            ("severity", "p1"),
            ("policy", "personal"),
        ])
        .await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
    let reached = db::alarm_people(&w.engine.db, id).await.unwrap();
    assert_eq!(reached.len(), 2);
}

#[tokio::test]
async fn safety_2_every_alarm_is_on_everyones_list() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Dentist"),
            ("severity", "p3"),
            ("policy", "personal"),
            ("person", "dylan"),
        ])
        .await;
    assert_eq!(who(&w.ha.take()), ["dylan"]);
    let sams = w.engine.agent_alarms("sam").await.unwrap();
    assert!(sams.iter().any(|a| a.id == id));
}

#[tokio::test]
async fn safety_3_drills_are_labelled() {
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
    w.act(
        id,
        Action::AllClear {
            reason: ClearReason::PlannedWork,
        },
    )
    .await
    .unwrap();
    assert!(
        w.grafana.silences.lock().unwrap().is_empty(),
        "drills never silence Grafana"
    );
    let a = w.alarm(id).await;
    assert!(a.is_drill && !a.source_firing);
    // Undo works on a drill too.
    w.act(id, Action::Reopen).await.unwrap();
    assert!(w.alarm(id).await.is_active());
}
