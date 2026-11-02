//! Quiet hours (P22): Grafana's mute timings hold hub-run steps, repeats,
//! Follow and re-alerts below Level 4, and never touch Level 4.

use super::*;
use crate::defaults::builtin_routes;
use crate::quiet::{parse_timings, StepQuiet};
use crate::time::MINUTE;
use chrono::{TimeZone, Utc};

/// Unix millis for a UTC time on Mon Nov 2, 2026 (the day `START` is on).
fn nov2(h: u32, m: u32) -> i64 {
    Utc.with_ymd_and_hms(2026, 11, 2, h, m, 0)
        .unwrap()
        .timestamp_millis()
}

/// The ready-made routes, with `household` muted from `start` to 7:00 AM UTC.
fn quiet_household(w: &World, start: &str) {
    w.engine.set_timings(parse_timings(&serde_json::json!([{
        "name": "nights",
        "time_intervals": [{ "times": [{ "start_time": start, "end_time": "07:00" }] }]
    }])));
    let mut routes = builtin_routes();
    for r in routes.iter_mut().filter(|r| r.name == "household") {
        for s in &mut r.steps {
            s.quiet = StepQuiet {
                mute: vec!["nights".into()],
                active: vec![],
            };
        }
    }
    w.engine.set_routes(routes);
}

async fn advance_to(w: &World, at: i64) {
    let by = at - w.clock.now_ms();
    w.advance(by).await;
}

#[tokio::test]
async fn a_step_in_quiet_hours_waits_until_they_end() {
    let w = world().await;
    quiet_household(&w, "00:00");
    // 2:17 AM: inside quiet hours.
    let id = w
        .fire(&[("alertname", "Fridge"), ("severity", "warning")])
        .await;
    assert!(w.ha.take().is_empty());
    assert!(w.events(id).await.contains(&"quiet".to_string()));

    // Follow doesn't deliver a held step either.
    w.away("sam").await;
    w.advance(3 * MINUTE).await;
    assert!(w.ha.take().is_empty());

    advance_to(&w, nov2(6, 59)).await;
    assert!(w.ha.take().is_empty());
    advance_to(&w, nov2(7, 0)).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);

    // Repeats run normally afterwards.
    w.advance(60 * MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}

#[tokio::test]
async fn level_4_ignores_quiet_hours() {
    let w = world().await;
    quiet_household(&w, "00:00");
    w.fire(&[("alertname", "Smoke"), ("severity", "emergency")])
        .await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
    // And repeats every minute through them.
    w.advance(MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}

#[tokio::test]
async fn repeats_are_held_until_quiet_hours_end() {
    let w = world().await;
    // Quiet from 3:00 AM; the alarm fires at 2:17 AM.
    quiet_household(&w, "03:00");
    let id = w
        .fire(&[("alertname", "Garage open"), ("severity", "warning")])
        .await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);

    // The hourly repeat at 3:17 AM is held.
    advance_to(&w, nov2(3, 17)).await;
    assert!(w.ha.take().is_empty());
    assert!(w.events(id).await.contains(&"quiet".to_string()));

    // 7:00 AM: one repeat, then hourly again.
    advance_to(&w, nov2(7, 0)).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
    w.advance(59 * MINUTE).await;
    assert!(w.ha.take().is_empty());
    w.advance(MINUTE).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}

#[tokio::test]
async fn a_snooze_ending_in_quiet_hours_realerts_when_they_end() {
    let w = world().await;
    quiet_household(&w, "03:00");
    let id = w
        .fire(&[("alertname", "Garage open"), ("severity", "warning")])
        .await;
    w.ha.take();
    w.ack(id, "dylan", None).await.unwrap();
    w.engine
        .act(
            id,
            Action::Snooze {
                until: nov2(4, 0),
                note: None,
            },
            &Actor::person("dylan", "iPhone"),
        )
        .await
        .unwrap();
    w.ha.take();

    // 4:00 AM: back to Triggered, but nobody's woken.
    advance_to(&w, nov2(4, 0)).await;
    assert_eq!(
        w.alarm(id).await.state(),
        lockdown_protocol::AlarmState::Triggered
    );
    assert!(w.ha.take().is_empty());

    advance_to(&w, nov2(7, 0)).await;
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
}
