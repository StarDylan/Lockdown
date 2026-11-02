//! Reconciliation with Grafana, restarts, and iPhone action identifiers.

use super::*;
use crate::db;
use crate::time::MINUTE;

fn active(pairs: &[(&str, &str)], state: &str, silenced: bool) -> ActiveAlert {
    ActiveAlert {
        labels: labels(pairs),
        annotations: Labels::new(),
        fingerprint: None,
        status: ActiveAlertStatus {
            state: state.into(),
            silenced_by: if silenced { vec!["s".into()] } else { vec![] },
            inhibited_by: vec![],
        },
    }
}

#[tokio::test]
async fn reconciliation_finds_missed_alerts_and_resolves_gone_ones() {
    let w = world().await;
    let leak = [("alertname", "Leak"), ("severity", "critical")];
    let other = [("alertname", "CPU hot")]; // not a Lockdown alert
    w.engine
        .reconcile(vec![
            active(&leak, "active", false),
            active(&other, "active", false),
        ])
        .await
        .unwrap();
    let alarms = db::active_alarms(&w.engine.db).await.unwrap();
    assert_eq!(alarms.len(), 1);
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);

    // Next pass: unchanged, nothing new.
    w.engine
        .reconcile(vec![active(&leak, "active", false)])
        .await
        .unwrap();
    assert!(w.ha.take().is_empty());

    // Gone from Grafana: resolved.
    w.engine.reconcile(vec![]).await.unwrap();
    assert!(db::active_alarms(&w.engine.db).await.unwrap().is_empty());
}

#[tokio::test]
async fn reconciliation_respects_silences_and_quiet_hours_except_level_4() {
    let w = world().await;
    let fridge = [("alertname", "Fridge"), ("severity", "warning")];
    let smoke = [("alertname", "Smoke"), ("severity", "emergency")];
    let freezer = [("alertname", "Freezer"), ("severity", "emergency")];
    w.engine
        .reconcile(vec![
            active(&fridge, "suppressed", false), // quiet hours
            active(&smoke, "suppressed", false),  // quiet hours, but Level 5
            active(&freezer, "suppressed", true), // silenced by Dylan
        ])
        .await
        .unwrap();
    let alarms = db::active_alarms(&w.engine.db).await.unwrap();
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0].alertname, "Smoke");
}

#[tokio::test]
async fn timers_survive_a_restart() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Freezer failing"),
            ("severity", "critical"),
            ("route", "critical"),
        ])
        .await;
    w.ha.take();
    let pool = w.engine.db.clone();
    let clock = w.clock.clone();
    drop(w);

    let w2 = world_on(pool, clock).await; // "restart": a new engine, same database
    w2.advance(10 * MINUTE).await;
    assert_eq!(w2.alarm(id).await.current_step, 2);
    assert!(w2.ha.take().iter().any(|m| m.person_id == "sam"));
}

#[tokio::test]
async fn iphone_action_identifiers_ack_the_right_person() {
    let w = world().await;
    let id = w
        .fire(&[("alertname", "Fridge"), ("severity", "warning")])
        .await;
    let p = w.ha.take();
    let sams = p.iter().find(|m| m.person_id == "sam").unwrap();
    let data = crate::ha::push_service_data(sams);
    let action = data["data"]["actions"][0]["action"].as_str().unwrap();
    let parsed = crate::notify::parse_action(action).unwrap();
    assert_eq!((parsed.alarm_id, parsed.person_id.as_str()), (id, "sam"));
}
