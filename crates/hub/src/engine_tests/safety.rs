//! The safety rules (`docs/routing.md` § Safety rules) and level behaviour.

use super::*;
use crate::engine::{Action, Actor, ClearReason};
use crate::time::MINUTE;
use lockdown_protocol::Level;

#[tokio::test]
async fn safety_1_a_layer_that_reaches_nobody_goes_to_everyone() {
    let w = world().await;
    // `personal` without a `person` label reaches nobody by itself.
    let id = w
        .fire(&[
            ("alertname", "Leak"),
            ("severity", "p-high"),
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
            ("severity", "p-low"),
            ("policy", "personal"),
            ("person", "dylan"),
        ])
        .await;
    assert_eq!(who(&w.ha.take()), ["dylan"]);
    let sams = w.engine.agent_alarms("sam").await.unwrap();
    assert!(sams.iter().any(|a| a.id == id));
}

#[tokio::test]
async fn safety_5_if_nobody_could_be_told_everyone_is_tried_until_one_is() {
    use std::sync::atomic::Ordering::SeqCst;
    let w = world().await;
    // Home Assistant is restarting when the freezer alarm fires for the admins.
    w.ha.down.store(true, SeqCst);
    let id = w
        .fire(&[
            ("alertname", "Freezer"),
            ("severity", "p-high"),
            ("policy", "admin"),
        ])
        .await;
    // Dylan's own rules still have pushes to come, so nothing is forced yet.
    assert!(!w.events(id).await.contains(&"undelivered".to_string()));
    // 15 minutes on, his last rule has failed too: everyone is tried, and
    // again every minute. Failures aren't written down again each minute.
    w.advance(15 * MINUTE).await;
    assert!(w.events(id).await.contains(&"undelivered".to_string()));
    let failed = db::deliveries(&w.engine.db, id).await.unwrap().len();
    w.advance(MINUTE).await;
    w.advance(MINUTE).await;
    assert!(w.ha.take().is_empty());
    assert_eq!(
        db::deliveries(&w.engine.db, id).await.unwrap().len(),
        failed
    );
    // Home Assistant is back: the next try reaches both phones, Sam's
    // too, though the policy only named the admins. Then it stops.
    w.ha.down.store(false, SeqCst);
    w.advance(MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
    assert!(w.events(id).await.contains(&"last_resort".to_string()));
    assert_eq!(db::alarm_people(&w.engine.db, id).await.unwrap().len(), 2);
    w.advance(5 * MINUTE).await;
    assert!(w.ha.take().is_empty());
}

#[tokio::test]
async fn safety_5_one_person_told_is_enough_and_an_ack_stops_the_retries() {
    use std::sync::atomic::Ordering::SeqCst;
    let w = world().await;
    // Sam's phone was never set up; Dylan's works. Dylan is told, so
    // nothing is forced.
    let mut sam = db::person(&w.engine.db, "sam").await.unwrap().unwrap();
    sam.ha_notify_service = None;
    db::upsert_person(&w.engine.db, &sam, START).await.unwrap();
    let id = w
        .fire(&[("alertname", "Printer"), ("severity", "p-low")])
        .await;
    assert_eq!(who(&w.ha.take()), ["dylan"]);
    assert!(!w.events(id).await.contains(&"undelivered".to_string()));

    // With Home Assistant down nobody is told, and the hub keeps trying
    // until someone acknowledges on the hub page.
    w.ha.down.store(true, SeqCst);
    let id = w
        .fire(&[("alertname", "Fridge"), ("severity", "p-low")])
        .await;
    assert!(w.events(id).await.contains(&"undelivered".to_string()));
    w.ack(id, "dylan").await.unwrap();
    w.ha.down.store(false, SeqCst);
    w.advance(5 * MINUTE).await;
    assert!(w.ha.take().is_empty());
}

#[tokio::test]
async fn safety_3_drills_are_labelled() {
    let w = world().await;
    let id = w
        .engine
        .drill(Level::High, None, &Actor::person("dylan", "API"))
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
