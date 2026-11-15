//! User stories from `docs/user-stories.md`.

use super::*;
use crate::engine::{Action, ClearReason};
use crate::notify::PushKind;
use crate::time::{MINUTE, SECOND};
use lockdown_protocol::{AlarmState, Level};

#[tokio::test]
async fn story_1_fridge_door() {
    let w = world().await;
    let fridge = [("alertname", "Fridge too warm"), ("severity", "p-medium")];
    let id = w.fire(&fridge).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert!(p
        .iter()
        .all(|m| m.level == Level::Medium && m.kind == PushKind::Alert));
    assert!(p[0].title.starts_with("P-medium · "), "{}", p[0].title);

    // Grafana repeats its webhook: no duplicate deliveries.
    assert_eq!(w.fire(&fridge).await, id);
    assert!(w.ha.take().is_empty());

    w.advance(2 * MINUTE).await;
    w.ack(id, "sam").await.unwrap();
    assert_eq!(w.alarm(id).await.state(), AlarmState::Acknowledged);
    assert_eq!(
        w.ha.cleared.lock().unwrap().as_slice(),
        [("mobile_app_sams_iphone".to_string(), id)]
    );

    // Sam's ack stops everyone's remaining rules, Dylan's 30-minute push too.
    w.advance(60 * MINUTE).await;
    assert!(w.ha.take().is_empty());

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
async fn story_7_freezer_at_2_am() {
    let w = world().await;
    let freezer = [
        ("alertname", "Freezer failing"),
        ("severity", "p-high"),
        ("policy", "critical"),
    ];
    let id = w.fire(&freezer).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan"], "layer 1 is the admins");
    assert_eq!(p[0].level, Level::High);

    // 2:19 AM Dylan's own rule pushes him again while he sleeps.
    w.advance(5 * MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan"]);

    // 2:24 AM layer 2, everyone: Sam is reached.
    w.advance(5 * MINUTE).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["sam"]);
    assert_eq!(p[0].kind, PushKind::Alert);

    // 2:25 AM Sam acks: everything still to come stops, for both of them.
    w.advance(MINUTE).await;
    w.ack(id, "sam").await.unwrap();
    w.advance(30 * MINUTE).await;
    assert!(w.ha.take().is_empty());

    // Sam writes the note; anyone can change it later (D57).
    w.act(
        id,
        Action::SetNote {
            note: "Door was ajar behind the ice tray".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        w.alarm(id).await.note.as_deref(),
        Some("Door was ajar behind the ice tray")
    );

    // All clear: a silence until the source recovers.
    w.act(
        id,
        Action::AllClear {
            reason: ClearReason::Fixed,
        },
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

    // 9:12 AM Dylan adds to the note, even though it's resolved.
    w.act(
        id,
        Action::SetNote {
            note: "Door was ajar. Buying a door alarm.".into(),
        },
    )
    .await
    .unwrap();
    let ev = w.events(id).await;
    assert_eq!(
        ev,
        [
            "triggered",
            "layer",
            "layer",
            "ack",
            "note",
            "all_clear",
            "resolved",
            "note"
        ]
    );
}

#[tokio::test]
async fn story_8_smoke_reaches_everyone() {
    let w = world().await;
    let id = w
        .fire(&[("alertname", "Smoke in the kitchen"), ("severity", "e")])
        .await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert!(p[0].title.starts_with("CODE RED · "));
    assert_eq!(w.alarm(id).await.policy, "household");

    // Their rules push again at 1 and 3 minutes until someone acks.
    w.advance(MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
    w.advance(25 * SECOND).await;
    w.ack(id, "dylan").await.unwrap();
    w.advance(5 * MINUTE).await;
    assert!(
        w.ha.take().is_empty(),
        "the first ack stops everyone's rules"
    );
    // Sam hasn't acked, so Sam's own screens still show it (D18).
    let sams = w.engine.agent_alarms("sam").await.unwrap();
    assert!(sams.iter().any(|a| a.id == id && !a.acked_by_me));
}

#[tokio::test]
async fn story_4_washer_ends_on_ack() {
    let w = world().await;
    let washer = [
        ("alertname", "Washer finished"),
        ("severity", "p-low"),
        ("kind", "event"),
    ];
    let id = w.fire(&washer).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert_eq!(p[0].level, Level::Low);

    // An event ends when acked.
    w.advance(4 * 60 * MINUTE).await;
    w.ack(id, "sam").await.unwrap();
    let a = w.alarm(id).await;
    assert_eq!(a.state(), AlarmState::Resolved);
    assert_eq!(a.resolved_by.as_deref(), Some("event_ack"));
    // Grafana still firing the same series doesn't start it again.
    assert_eq!(w.fire(&washer).await, id);
}

#[tokio::test]
async fn later_pushes_say_how_long_its_been() {
    let w = world().await;
    w.rules(
        "dylan",
        &[(Level::Medium, 0, "phone"), (Level::Medium, 90, "phone")],
    )
    .await;
    w.rules("sam", &[]).await;
    w.fire(&[("alertname", "Garage open"), ("severity", "p-medium")])
        .await;
    w.ha.take();
    w.advance(90 * MINUTE).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan"]);
    assert!(p[0].message.contains("1 h 30 min ago"), "{}", p[0].message);
}
