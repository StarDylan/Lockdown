//! Alarms raised over MQTT (D62), the way the Home Assistant blueprints
//! do it.

use super::*;
use crate::mqtt::alarms::{handle, RAISE_TOPIC, RESOLVE_TOPIC};
use lockdown_protocol::Level;

async fn active(w: &World) -> Vec<db::AlarmRow> {
    db::active_alarms(&w.engine.db).await.unwrap()
}

#[tokio::test]
async fn an_automation_raises_and_ends_an_alarm() {
    let w = world().await;
    let raise = br#"{"title": "Fern is dry", "level": "p-low", "key": "sensor.fern",
        "description": "Soil moisture 18%"}"#;
    handle(&w.engine, RAISE_TOPIC, raise).await.unwrap();
    let a = active(&w).await.remove(0);
    assert_eq!((a.title.as_str(), a.level()), ("Fern is dry", Level::Low));
    assert!(a.is_from_api() && a.source_firing);
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);

    // The automation runs again (Home Assistant restarted): same alarm.
    handle(&w.engine, RAISE_TOPIC, raise).await.unwrap();
    assert_eq!(active(&w).await.len(), 1);
    assert!(w.ha.take().is_empty());

    // The plant is watered.
    let over = br#"{"title": "Fern is dry", "key": "sensor.fern"}"#;
    handle(&w.engine, RESOLVE_TOPIC, over).await.unwrap();
    assert!(active(&w).await.is_empty());
    assert_eq!(w.alarm(a.id).await.resolved_by.as_deref(), Some("api"));
    // Saying it again is harmless.
    handle(&w.engine, RESOLVE_TOPIC, over).await.unwrap();
    assert!(w.events(a.id).await.contains(&"source".to_string()));
}

#[tokio::test]
async fn a_muddled_request_still_raises_the_alarm_and_says_what_was_wrong() {
    let w = world().await;
    // Nobody reads an answer over MQTT, so a real problem is never dropped
    // for a typo: unknown level and policy fall back, and the timeline says so.
    let body = br#"{"title": "Leak", "level": "urgent", "policy": "plumbers", "key": "leak"}"#;
    handle(&w.engine, RAISE_TOPIC, body).await.unwrap();
    let a = active(&w).await.remove(0);
    assert_eq!((a.level(), a.policy.as_str()), (Level::Medium, "household"));
    let notices = w
        .events(a.id)
        .await
        .iter()
        .filter(|e| *e == "notice")
        .count();
    assert_eq!(notices, 2);
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);

    // What can't be read at all is refused, in words.
    let e = handle(&w.engine, RAISE_TOPIC, b"Leak!").await.unwrap_err();
    assert!(e.starts_with("expected JSON"), "{e}");
    let e = handle(&w.engine, RAISE_TOPIC, br#"{"title": " "}"#)
        .await
        .unwrap_err();
    assert_eq!(e, "title must be 1 to 200 characters");
    assert_eq!(active(&w).await.len(), 1);
}

#[tokio::test]
async fn a_grafana_rule_with_an_unknown_policy_says_so_on_the_timeline() {
    let w = world().await;
    let id = w
        .fire(&[
            ("alertname", "Freezer"),
            ("severity", "p-high"),
            ("policy", "crtical"),
        ])
        .await;
    assert_eq!(w.alarm(id).await.policy, "household");
    assert!(w.events(id).await.contains(&"notice".to_string()));
    // A rule with nothing wrong has no notice.
    let ok = w
        .fire(&[("alertname", "Fridge"), ("severity", "p-medium")])
        .await;
    assert!(!w.events(ok).await.contains(&"notice".to_string()));
}
