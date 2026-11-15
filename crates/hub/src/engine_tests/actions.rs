//! Actions on alarms: Mark as triggered, snooze, Reopen, the note, state
//! checks, `depends`.

use super::*;
use crate::engine::{Action, ClearReason};
use crate::notify::PushKind;
use crate::time::MINUTE;
use lockdown_protocol::AlarmState;

#[tokio::test]
async fn mark_as_triggered_starts_everyones_rules_again() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Freezer failing"),
            ("severity", "p-high"),
            ("policy", "critical"),
        ])
        .await;
    w.ha.take();
    w.advance(MINUTE).await;
    w.ack(id, "dylan").await.unwrap();
    w.advance(30 * MINUTE).await;
    assert_eq!(w.alarm(id).await.current_layer, 1);
    assert!(w.ha.take().is_empty());

    w.act(id, Action::Unack).await.unwrap();
    assert_eq!(w.alarm(id).await.state(), AlarmState::Triggered);
    assert_eq!(who(&w.ha.take()), ["dylan"], "his rules from the start");
    // Layer 2 is 10 minutes after layer 1, counted from now.
    w.advance(5 * MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan"]);
    w.advance(5 * MINUTE).await;
    assert_eq!(w.alarm(id).await.current_layer, 2);
    assert_eq!(who(&w.ha.take()), ["sam"]);
}

#[tokio::test]
async fn snooze_returns_to_triggered() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "NAS disk"),
            ("severity", "p-low"),
            ("policy", "admin"),
        ])
        .await;
    w.ack(id, "dylan").await.unwrap();
    w.ha.take();
    let until = w.clock.now_ms() + 60 * MINUTE;
    w.act(id, Action::Snooze { until }).await.unwrap();
    w.advance(59 * MINUTE).await;
    assert_eq!(w.alarm(id).await.state(), AlarmState::Acknowledged);
    w.advance(MINUTE).await;
    assert_eq!(w.alarm(id).await.state(), AlarmState::Triggered);
    assert!(w.events(id).await.contains(&"unack".to_string()));
    assert_eq!(who(&w.ha.take()), ["dylan"]);
}

#[tokio::test]
async fn actions_check_the_state() {
    let w = world().await;
    let id = w
        .fire(&[("alertname", "Fridge"), ("severity", "p-medium")])
        .await;
    assert!(w.act(id, Action::Unack).await.is_err());
    let until = w.clock.now_ms() + MINUTE;
    assert!(w.act(id, Action::Snooze { until }).await.is_err());
    assert!(w.act(id, Action::Reopen).await.is_err());
    assert!(
        w.act(id, Action::EscalateNow).await.is_err(),
        "household has one layer"
    );
}

#[tokio::test]
async fn the_note_is_one_field_anyone_can_edit() {
    let w = world().await;
    let id = w
        .fire(&[("alertname", "Fridge"), ("severity", "p-medium")])
        .await;
    let set = |n: &str| Action::SetNote { note: n.into() };
    w.act(id, set("  Checking it  ")).await.unwrap();
    assert_eq!(w.alarm(id).await.note.as_deref(), Some("Checking it"));
    // Saving the same text again isn't a change.
    w.act(id, set("Checking it")).await.unwrap();
    w.engine
        .act(
            id,
            set("Door was open"),
            &crate::engine::Actor::person("sam", "hub page"),
        )
        .await
        .unwrap();
    assert_eq!(w.alarm(id).await.note.as_deref(), Some("Door was open"));
    w.act(id, set("")).await.unwrap();
    assert_eq!(w.alarm(id).await.note, None);
    let notes = w.events(id).await.iter().filter(|e| *e == "note").count();
    assert_eq!(notes, 3);
    // Acking doesn't touch it.
    w.act(id, set("Still open")).await.unwrap();
    w.ack(id, "dylan").await.unwrap();
    assert_eq!(w.alarm(id).await.note.as_deref(), Some("Still open"));
}

#[tokio::test]
async fn undo_all_clear_while_still_firing() {
    let w = world().await;
    let labels = [("alertname", "Fridge"), ("severity", "p-medium")];
    let id = w.fire(&labels).await;
    w.act(
        id,
        Action::AllClear {
            reason: ClearReason::FalseAlarm,
        },
    )
    .await
    .unwrap();
    w.ha.take();
    w.act(id, Action::Reopen).await.unwrap();
    let a = w.alarm(id).await;
    assert_eq!(a.state(), AlarmState::Triggered);
    assert!(a.silence_id.is_none());
    assert_eq!(w.grafana.deleted.lock().unwrap().as_slice(), ["silence-1"]);
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}

#[tokio::test]
async fn depends_stays_quiet_while_the_parent_is_active() {
    let w = world().await;
    let power = [("alertname", "Power cut"), ("severity", "p-high")];
    w.fire(&power).await;
    w.ha.take();
    let child = w
        .fire(&[
            ("alertname", "Fridge"),
            ("severity", "p-medium"),
            ("depends", "Power cut"),
        ])
        .await;
    assert!(w.ha.take().is_empty());
    assert!(w.alarm(child).await.held);

    w.resolve(&power).await;
    let p = w.ha.take();
    assert!(p
        .iter()
        .any(|m| m.alarm_id == child && m.kind == PushKind::Alert));
    assert!(!w.alarm(child).await.held);
}
