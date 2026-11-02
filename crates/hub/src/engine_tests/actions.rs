//! Actions on alarms: Mark as triggered, snooze, Reopen, state checks, `depends`.

use super::*;
use crate::engine::{Action, Actor, ClearReason};
use crate::notify::PushKind;
use crate::time::MINUTE;
use lockdown_protocol::AlarmState;

#[tokio::test]
async fn mark_as_triggered_brings_alerts_and_escalation_back() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Freezer failing"),
            ("severity", "critical"),
            ("route", "critical"),
        ])
        .await;
    w.ha.take();
    w.advance(MINUTE).await;
    w.ack(id, "dylan", None).await.unwrap();
    w.advance(30 * MINUTE).await;
    assert_eq!(w.alarm(id).await.current_step, 1);
    assert!(w.ha.take().is_empty());

    w.engine
        .act(
            id,
            Action::Unack {
                reason: Some("Still warm".into()),
            },
            &Actor::person("dylan", "Mac"),
        )
        .await
        .unwrap();
    assert_eq!(w.alarm(id).await.state(), AlarmState::Triggered);
    assert_eq!(who(&w.ha.take()), ["dylan"], "full alert again");
    // Step 2 is 10 min after step 1, counted from now.
    w.advance(10 * MINUTE).await;
    assert_eq!(w.alarm(id).await.current_step, 2);
}

#[tokio::test]
async fn snooze_returns_to_triggered() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "NAS disk"),
            ("severity", "notice"),
            ("route", "admin"),
        ])
        .await;
    w.ack(id, "dylan", None).await.unwrap();
    let until = w.clock.now_ms() + 60 * MINUTE;
    w.engine
        .act(
            id,
            Action::Snooze { until, note: None },
            &Actor::person("dylan", "Mac"),
        )
        .await
        .unwrap();
    w.advance(59 * MINUTE).await;
    assert_eq!(w.alarm(id).await.state(), AlarmState::Acknowledged);
    w.advance(MINUTE).await;
    assert_eq!(w.alarm(id).await.state(), AlarmState::Triggered);
    assert!(w.events(id).await.contains(&"unack".to_string()));
}

#[tokio::test]
async fn actions_check_the_state() {
    let w = world().await;
    let id = w
        .fire(&[("alertname", "Fridge"), ("severity", "warning")])
        .await;
    let dylan = Actor::person("dylan", "API");
    assert!(w
        .engine
        .act(id, Action::Unack { reason: None }, &dylan)
        .await
        .is_err());
    assert!(w
        .engine
        .act(
            id,
            Action::Snooze {
                until: w.clock.now_ms() + MINUTE,
                note: None
            },
            &dylan
        )
        .await
        .is_err());
    assert!(w
        .engine
        .act(id, Action::Reopen { reason: None }, &dylan)
        .await
        .is_err());
    assert!(w
        .engine
        .act(id, Action::Note { note: " ".into() }, &dylan)
        .await
        .is_err());
    assert!(
        w.engine
            .act(id, Action::EscalateNow { note: None }, &dylan)
            .await
            .is_err(),
        "household has one step"
    );
}

#[tokio::test]
async fn reopen_after_all_clear_while_still_firing() {
    let w = world().await;
    let labels = [("alertname", "Fridge"), ("severity", "warning")];
    let id = w.fire(&labels).await;
    let dylan = Actor::person("dylan", "API");
    w.engine
        .act(
            id,
            Action::AllClear {
                reason: ClearReason::FalseAlarm,
                details: None,
            },
            &dylan,
        )
        .await
        .unwrap();
    w.ha.take();
    w.engine
        .act(
            id,
            Action::Reopen {
                reason: Some("It's real".into()),
            },
            &dylan,
        )
        .await
        .unwrap();
    let a = w.alarm(id).await;
    assert_eq!(a.state(), AlarmState::Triggered);
    assert!(a.silence_id.is_none());
    assert_eq!(w.grafana.deleted.lock().unwrap().as_slice(), ["silence-1"]);
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}

#[tokio::test]
async fn depends_stays_quiet_while_the_parent_is_active() {
    let w = world().await;
    let power = [("alertname", "Power cut"), ("severity", "critical")];
    w.fire(&power).await;
    w.ha.take();
    let child = w
        .fire(&[
            ("alertname", "Fridge"),
            ("severity", "warning"),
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
