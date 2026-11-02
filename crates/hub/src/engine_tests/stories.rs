//! User stories from `docs/user-stories.md`, and the safety rules.

use super::*;
use crate::engine::{Action, Actor, ClearReason};
use crate::notify::PushKind;
use crate::presence::Field;
use crate::time::{MINUTE, SECOND};
use lockdown_protocol::{AlarmState, Level};

#[tokio::test]
async fn story_1_fridge_door() {
    let w = world().await;
    let fridge = [("alertname", "Fridge too warm"), ("severity", "warning")];
    let id = w.fire(&fridge).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert!(p
        .iter()
        .all(|m| m.level == Level::Warning && m.kind == PushKind::Alert));

    // Grafana repeats its webhook: no duplicate deliveries.
    assert_eq!(w.fire(&fridge).await, id);
    assert!(w.ha.take().is_empty());

    w.advance(2 * MINUTE).await;
    w.ack(id, "sam", None).await.unwrap();
    assert_eq!(w.alarm(id).await.state(), AlarmState::Acknowledged);
    assert_eq!(
        w.ha.cleared.lock().unwrap().as_slice(),
        [("mobile_app_sams_iphone".to_string(), id)]
    );

    // The hourly repeat goes to Dylan only.
    w.advance(60 * MINUTE).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan"]);
    assert_eq!(p[0].kind, PushKind::Repeat);

    w.resolve(&fridge).await;
    let a = w.alarm(id).await;
    assert_eq!(a.state(), AlarmState::Resolved);
    assert_eq!(a.resolved_by.as_deref(), Some("grafana"));
    // No "all clear" push; both phones' alerts are taken away.
    assert!(w.ha.take().is_empty());
    let mut cleared: Vec<String> =
        w.ha.cleared
            .lock()
            .unwrap()
            .iter()
            .map(|(s, _)| s.clone())
            .collect();
    cleared.sort();
    cleared.dedup();
    assert_eq!(
        cleared,
        ["mobile_app_dylans_iphone", "mobile_app_sams_iphone"]
    );
}

#[tokio::test]
async fn story_5_garage_while_dylan_is_away() {
    let w = world().await;
    w.away("dylan").await;
    w.fire(&[
        ("alertname", "Garage open"),
        ("severity", "warning"),
        ("route", "home"),
    ])
    .await;
    assert_eq!(who(&w.ha.take()), ["sam"]);
}

#[tokio::test]
async fn story_6_medication_with_backup() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Medication"),
            ("severity", "warning"),
            ("route", "with-backup"),
            ("person", "sam"),
            ("backup", "dylan"),
        ])
        .await;
    assert_eq!(who(&w.ha.take()), ["sam"]);
    w.advance(15 * MINUTE).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["sam"]);
    assert_eq!(p[0].kind, PushKind::Repeat);
    w.advance(15 * MINUTE).await;
    let p = w.ha.take();
    // 9:30: Sam's repeat and step 2 for Dylan.
    assert!(p
        .iter()
        .any(|m| m.person_id == "dylan" && m.kind == PushKind::Alert));
    assert_eq!(w.alarm(id).await.current_step, 2);
}

#[tokio::test]
async fn story_7_freezer_at_2_am() {
    let w = world().await;
    let freezer = [
        ("alertname", "Freezer failing"),
        ("severity", "critical"),
        ("route", "critical"),
    ];
    let id = w.fire(&freezer).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan"], "step 1 is the admin");
    assert_eq!(p[0].level, Level::Critical);

    // Repeats every 2 min while Dylan sleeps.
    w.advance(2 * MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan"]);

    // 2:24 AM step 2, whoever's home: adds Sam (Dylan isn't re-alerted).
    w.advance(8 * MINUTE).await;
    let p = w.ha.take();
    assert!(p
        .iter()
        .any(|m| m.person_id == "sam" && m.kind == PushKind::Alert));
    assert!(!p
        .iter()
        .any(|m| m.person_id == "dylan" && m.kind == PushKind::Alert));

    // 2:25 AM Sam acks with a note: step 3 is cancelled.
    w.advance(MINUTE).await;
    w.ha.take();
    w.ack(id, "sam", Some("Going down to check it now"))
        .await
        .unwrap();
    w.advance(15 * MINUTE).await;
    let a = w.alarm(id).await;
    assert_eq!(a.current_step, 2);
    assert_eq!(
        a.level(),
        Level::Critical,
        "no raise to Level 5 after an ack"
    );
    // Dylan keeps getting repeats until Dylan acks.
    assert!(w.ha.take().iter().all(|m| m.person_id == "dylan"));
    w.ack(id, "dylan", None).await.unwrap();
    w.advance(10 * MINUTE).await;
    assert!(w.ha.take().is_empty());

    // Sam presses All clear: a silence until the source recovers.
    w.engine
        .act(
            id,
            Action::AllClear {
                reason: ClearReason::Fixed,
                details: Some("Door was ajar behind the ice tray".into()),
            },
            &Actor::person("sam", "hub page"),
        )
        .await
        .unwrap();
    let a = w.alarm(id).await;
    assert_eq!(a.resolved_by.as_deref(), Some("all_clear"));
    assert!(a.source_firing);
    assert_eq!(a.silence_id.as_deref(), Some("silence-1"));

    // While silenced, Grafana still firing doesn't make a new alarm.
    assert_eq!(w.fire(&freezer).await, id);

    // 3:05 AM Grafana resolves: the silence is removed.
    w.resolve(&freezer).await;
    assert_eq!(w.grafana.deleted.lock().unwrap().as_slice(), ["silence-1"]);
    assert!(!w.alarm(id).await.source_firing);

    // 9:12 AM Dylan adds a note.
    w.engine
        .act(
            id,
            Action::Note {
                note: "Buying a door alarm".into(),
            },
            &Actor::person("dylan", "Mac"),
        )
        .await
        .unwrap();
    let ev = w.events(id).await;
    assert_eq!(
        ev,
        [
            "triggered",
            "step",
            "step",
            "ack",
            "ack",
            "all_clear",
            "resolved",
            "note"
        ]
    );
}

#[tokio::test]
async fn story_8_smoke_reaches_everyone_and_repeats_every_minute() {
    let w = world().await;
    // Both away and asleep: Level 5 ignores it (safety rule 1).
    w.away("dylan").await;
    w.away("sam").await;
    let id = w
        .fire(&[
            ("alertname", "Smoke in the kitchen"),
            ("severity", "emergency"),
        ])
        .await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert!(p[0].title.starts_with("CODE RED · "));
    assert_eq!(w.alarm(id).await.route, "household");

    w.advance(25 * SECOND).await;
    w.ack(id, "dylan", None).await.unwrap();
    w.advance(35 * SECOND).await;
    assert_eq!(who(&w.ha.take()), ["sam"], "Sam still gets repeats");
    w.ack(id, "sam", None).await.unwrap();
    w.advance(MINUTE).await;
    assert!(w.ha.take().is_empty());
}

#[tokio::test]
async fn story_4_washer_waits_for_someone_home_then_ends_on_ack() {
    let w = world().await;
    w.away("dylan").await;
    w.away("sam").await;
    w.advance(3 * MINUTE).await;
    let id = w
        .fire(&[
            ("alertname", "Washer finished"),
            ("severity", "notice"),
            ("route", "home-wait"),
            ("kind", "event"),
        ])
        .await;
    assert!(w.ha.take().is_empty());
    assert!(w.alarm(id).await.waiting);

    // Hours later Sam gets home; after the 2-minute settle Sam is told.
    w.advance(4 * 60 * MINUTE + 38 * MINUTE).await;
    w.engine
        .presence_changed("sam", Field::Home, Some(true))
        .await
        .unwrap();
    w.advance(MINUTE).await;
    assert!(w.ha.take().is_empty(), "not before the settle time");
    w.advance(MINUTE).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["sam"]);
    assert!(p[0].message.contains("4 h 40 min ago"), "{}", p[0].message);
    assert!(!w.alarm(id).await.waiting);

    // An event ends when acked.
    w.ack(id, "sam", None).await.unwrap();
    let a = w.alarm(id).await;
    assert_eq!(a.state(), AlarmState::Resolved);
    assert_eq!(a.resolved_by.as_deref(), Some("event_ack"));
    // Grafana still firing the same series doesn't start it again.
    let again = w
        .fire(&[
            ("alertname", "Washer finished"),
            ("severity", "notice"),
            ("route", "home-wait"),
            ("kind", "event"),
        ])
        .await;
    assert_eq!(again, id);
}
