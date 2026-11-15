//! Real alarms raised through the API (D61): the same escalation as
//! Grafana's, deduped by key, ended by the script, left alone by
//! reconciliation, and never silenced in Grafana.

use super::*;
use crate::engine::{ApiAlarm, ClearReason, Source};
use lockdown_protocol::Level;

fn spec(title: &str, key: Option<&str>) -> ApiAlarm {
    ApiAlarm {
        title: title.into(),
        source: Source::Api,
        level: Some(Level::High),
        policy: None,
        person: None,
        backup: None,
        event: false,
        depends: None,
        description: Some("From the garage script".into()),
        key: key.map(str::to_string),
    }
}

fn sam() -> Actor {
    Actor::person("sam", "API (garage)")
}

#[tokio::test]
async fn an_api_alarm_escalates_like_a_grafana_one_and_dedups_by_key() {
    let w = world().await;
    let (id, created) = w
        .engine
        .raise(spec("Garage door open", Some("garage")), &sam())
        .await
        .unwrap();
    assert!(created);
    let a = w.alarm(id).await;
    assert!(a.is_from_api() && !a.is_drill);
    assert_eq!(a.level, 3);
    assert_eq!(a.policy, "household");
    // Everyone's P-high rules ran: real pushes, not drills.
    let pushes = w.ha.take();
    assert_eq!(who(&pushes), vec!["dylan", "sam"]);
    assert!(pushes.iter().all(|p| !p.title.contains("DRILL")));

    // The script repeating itself (even at another level) is the same alarm.
    let mut again = spec("Garage door open", Some("garage"));
    again.level = Some(Level::Emergency);
    assert_eq!(w.engine.raise(again, &sam()).await.unwrap(), (id, false));
    assert!(w.ha.take().is_empty());
    // No key: a new alarm each time.
    let (other, created) = w
        .engine
        .raise(spec("Garage door open", None), &sam())
        .await
        .unwrap();
    assert!(created && other != id);
}

#[tokio::test]
async fn reconciliation_leaves_api_alarms_alone() {
    let w = world().await;
    let (id, _) = w
        .engine
        .raise(spec("Garage door open", Some("g")), &sam())
        .await
        .unwrap();
    // Grafana has no idea about it; it must stay active.
    w.engine.reconcile(vec![]).await.unwrap();
    assert_eq!(w.alarm(id).await.state, "triggered");
}

#[tokio::test]
async fn all_clear_makes_no_silence_and_holds_until_the_script_ends_it() {
    let w = world().await;
    let (id, _) = w
        .engine
        .raise(spec("Garage door open", Some("g")), &sam())
        .await
        .unwrap();
    w.act(
        id,
        Action::AllClear {
            reason: ClearReason::Fixed,
        },
    )
    .await
    .unwrap();
    assert!(w.grafana.silences.lock().unwrap().is_empty());
    let a = w.alarm(id).await;
    assert_eq!(a.state, "resolved");
    assert!(a.source_firing);

    // Still going in the script: it stays cleared, nothing new.
    let (same, created) = w
        .engine
        .raise(spec("Garage door open", Some("g")), &sam())
        .await
        .unwrap();
    assert_eq!((same, created), (id, false));

    // The script ends it; now the next raise is a new alarm.
    w.engine.source_ended(id, &sam()).await.unwrap();
    assert!(!w.alarm(id).await.source_firing);
    let (next, created) = w
        .engine
        .raise(spec("Garage door open", Some("g")), &sam())
        .await
        .unwrap();
    assert!(created && next != id);
}

#[tokio::test]
async fn the_script_resolves_its_own_alarm_but_not_grafanas() {
    let w = world().await;
    let (id, _) = w
        .engine
        .raise(spec("Garage door open", Some("g")), &sam())
        .await
        .unwrap();
    w.engine.source_ended(id, &sam()).await.unwrap();
    let a = w.alarm(id).await;
    assert_eq!(
        (a.state.as_str(), a.resolved_by.as_deref()),
        ("resolved", Some("api"))
    );
    assert!(!a.source_firing);

    let grafana = w
        .fire(&[("alertname", "Leak"), ("severity", "p-high")])
        .await;
    assert!(w.engine.source_ended(grafana, &sam()).await.is_err());
    assert_eq!(w.alarm(grafana).await.state, "triggered");
}
