//! Escalation policies and personal notification rules (D55): who an
//! alarm reaches, layer by layer, and how each person is told.

use super::*;
use crate::notify::PushKind;
use crate::time::MINUTE;
use lockdown_protocol::{AlarmState, Level};

const FREEZER: &[(&str, &str)] = &[
    ("alertname", "Freezer failing"),
    ("severity", "p-high"),
    ("policy", "critical"),
];

#[tokio::test]
async fn personal_rules_run_once_each_then_stop() {
    let w = world().await;
    w.rules(
        "dylan",
        &[
            (Level::Medium, 0, "phone"),
            (Level::Medium, 5, "phone"),
            (Level::Medium, 15, "phone"),
        ],
    )
    .await;
    w.rules("sam", &[(Level::Medium, 0, "phone")]).await;
    let id = w
        .fire(&[("alertname", "Fridge too warm"), ("severity", "p-medium")])
        .await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert!(p
        .iter()
        .all(|m| m.kind == PushKind::Alert && m.level == Level::Medium));

    w.advance(5 * MINUTE).await;
    let p = w.ha.take();
    assert_eq!(who(&p), ["dylan"]);
    assert_eq!(p[0].kind, PushKind::Repeat);
    w.advance(10 * MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan"]);

    // The rules are used up: nothing repeats on its own, not even hours later.
    w.advance(6 * 60 * MINUTE).await;
    assert!(w.ha.take().is_empty());
    assert_eq!(w.alarm(id).await.state(), AlarmState::Triggered);
}

#[tokio::test]
async fn rules_are_per_level() {
    let w = world().await;
    w.rules(
        "dylan",
        &[(Level::Low, 0, "desktop"), (Level::High, 0, "phone")],
    )
    .await;
    w.rules("sam", &[]).await;
    let id = w
        .fire(&[("alertname", "NAS disk 80%"), ("severity", "p-low")])
        .await;
    // Dylan only wants P-low on his computer (none is linked); Sam wants
    // nothing. That would tell nobody, so everyone's phone is tried
    // (safety rule 5).
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
    let d = db::deliveries(&w.engine.db, id).await.unwrap();
    assert_eq!(
        (d[0].channel.as_str(), d[0].outcome.as_str()),
        ("desktop", "failed")
    );
    assert!(w.events(id).await.contains(&"no_rules".to_string()));

    w.fire(&[("alertname", "Leak"), ("severity", "p-high")])
        .await;
    assert_eq!(who(&w.ha.take()), ["dylan"]);
}

#[tokio::test]
async fn the_first_ack_stops_everyones_rules_and_later_layers() {
    let w = world().await;
    let id = w.fire(FREEZER).await;
    // Layer 1 is the admins: Dylan.
    assert_eq!(who(&w.ha.take()), ["dylan"]);
    w.advance(2 * MINUTE).await;
    w.ack(id, "dylan").await.unwrap();
    // His 5- and 15-minute pushes and layer 2 (everyone at 10 min) are off.
    w.advance(60 * MINUTE).await;
    assert!(w.ha.take().is_empty());
    assert_eq!(w.alarm(id).await.current_layer, 1);
}

#[tokio::test]
async fn an_unacked_alarm_reaches_the_next_layer() {
    let w = world().await;
    let id = w.fire(FREEZER).await;
    w.ha.take();
    w.advance(5 * MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan"], "his own 5-minute rule");
    w.advance(5 * MINUTE).await;
    // Layer 2 is everyone: Sam starts his rules; Dylan isn't started again.
    assert_eq!(who(&w.ha.take()), ["sam"]);
    assert_eq!(w.alarm(id).await.current_layer, 2);
    let reached = db::alarm_people(&w.engine.db, id).await.unwrap();
    assert_eq!(reached, [("dylan".to_string(), 1), ("sam".to_string(), 2)]);
    w.advance(5 * MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"], "Dylan at 15, Sam at 5");
}

#[tokio::test]
async fn escalate_now_runs_the_next_layer_straight_away() {
    let w = world().await;
    let id = w.fire(FREEZER).await;
    w.ha.take();
    w.act(id, Action::EscalateNow).await.unwrap();
    assert_eq!(who(&w.ha.take()), ["sam"]);
    assert_eq!(w.alarm(id).await.current_layer, 2);
    assert!(w.act(id, Action::EscalateNow).await.is_err(), "no layer 3");
}

#[tokio::test]
async fn backup_layers_and_missing_people() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Medication"),
            ("severity", "p-medium"),
            ("policy", "with-backup"),
            ("person", "sam"),
            ("backup", "dylan"),
        ])
        .await;
    assert_eq!(who(&w.ha.take()), ["sam"]);
    w.advance(30 * MINUTE).await;
    let p = w.ha.take();
    // Sam's own 30-minute rule, and Dylan reached as the backup.
    assert_eq!(who(&p), ["dylan", "sam"]);
    assert_eq!(w.alarm(id).await.current_layer, 2);

    // No person label: a layer that reaches nobody goes to everyone.
    w.fire(&[
        ("alertname", "Reminder"),
        ("severity", "p-medium"),
        ("policy", "personal"),
    ])
    .await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}

#[tokio::test]
async fn unknown_and_old_labels_still_work() {
    let w = world().await;
    // An old five-level rule: `route` and `warning` still map across.
    let id = w
        .fire(&[
            ("alertname", "Old rule"),
            ("severity", "warning"),
            ("route", "admin"),
        ])
        .await;
    let a = w.alarm(id).await;
    assert_eq!((a.level(), a.policy.as_str()), (Level::Medium, "admin"));
    assert_eq!(who(&w.ha.take()), ["dylan"]);
    // A policy that doesn't exist falls back to Household.
    let id = w
        .fire(&[
            ("alertname", "Typo"),
            ("severity", "p-medium"),
            ("policy", "nope"),
        ])
        .await;
    assert_eq!(w.alarm(id).await.policy, "household");
}
