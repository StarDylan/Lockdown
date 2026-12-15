//! The health check: quiet integrations, heartbeat-only integrations,
//! failed notifications, and the report to the monitor.

use super::*;
use crate::engine::{Event, Outcome};
use crate::web::tests::{hub, Hub};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A Grafana watchdog integration on the hub's service, made now.
async fn watchdog(h: &Hub, hours: i64, heartbeat_only: bool) -> db::Integration {
    let db = &h.state.engine.db;
    let now = h.state.engine.now();
    let (id, _) = db::create_integration(db, h.service.id, "Grafana watchdog", "grafana", now)
        .await
        .unwrap();
    db::set_integration_watch(db, id, hours, heartbeat_only)
        .await
        .unwrap();
    db::integration(db, id).await.unwrap().unwrap()
}

#[tokio::test]
async fn a_quiet_integration_fails_the_check_until_it_sends_again() {
    let h = hub().await;
    let e = &h.state.engine;
    let i = watchdog(&h, 2, true).await;
    assert!(problems(e).await.unwrap().is_empty(), "two hours to start");
    h.clock.advance(3 * HOUR);
    assert_eq!(
        problems(e).await.unwrap(),
        ["Grafana watchdog on Appliances hasn't sent anything for 3 hours; it should send something every 2 hours."]
    );
    // A heartbeat: the integration is alive, and no incident opens.
    let r = e
        .ingest(&h.service, Some(&i), Event::trigger("Watchdog"))
        .await
        .unwrap();
    assert_eq!((r.result, r.incident), (Outcome::Heartbeat, None));
    assert!(problems(e).await.unwrap().is_empty());
    assert!(db::incidents(&e.db, &Default::default())
        .await
        .unwrap()
        .is_empty());
    h.clock.advance(5 * HOUR);
    let p = problems(e).await.unwrap();
    assert!(p[0].contains("has sent nothing for 5 hours"), "{p:?}");
}

#[tokio::test]
async fn an_integration_that_isnt_watched_never_fails() {
    let h = hub().await;
    watchdog(&h, 0, false).await;
    h.clock.advance(1000 * HOUR);
    assert!(problems(&h.state.engine).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_failed_notification_in_the_last_hour_fails_the_check() {
    let h = hub().await;
    let e = &h.state.engine;
    let n = e
        .ingest(&h.service, None, Event::trigger("Leak"))
        .await
        .unwrap()
        .incident
        .unwrap();
    for (result, reason) in [
        ("failed", "Home Assistant said: no such service."),
        ("failed", "Home Assistant said: still no."),
        ("not_connected", "Home Assistant isn't connected."),
    ] {
        sqlx::query(
            "INSERT INTO deliveries (incident, person_id, label, at, result, reason)
             VALUES (?, 1, 'iPhone · critical push', ?, ?, ?)",
        )
        .bind(n)
        .bind(e.now())
        .bind(result)
        .bind(reason)
        .execute(&e.db)
        .await
        .unwrap();
    }
    assert_eq!(
        problems(e).await.unwrap(),
        [format!("Couldn't notify Dylan by iPhone · critical push about #{n}: Home Assistant said: still no (and 1 more).")]
    );
    h.clock.advance(EVERY + 1);
    assert!(problems(e).await.unwrap().is_empty(), "an hour later");
}

#[test]
fn reports_add_their_state_to_the_url() {
    let base = "https://cronitor.link/p/abc123/lockdown";
    assert_eq!(
        report_url(base, &[]).unwrap(),
        "https://cronitor.link/p/abc123/lockdown?state=complete"
    );
    let url = report_url(&format!("{base}?env=home"), &["Grafana & HA: down.".into()]).unwrap();
    assert_eq!(
        url,
        "https://cronitor.link/p/abc123/lockdown?env=home&state=fail&message=Grafana+%26+HA%3A+down."
    );
    assert!(report_url("not a url", &[]).is_err());
}

/// One HTTP request on a local port: answers 200 and hands back its first line.
async fn monitor() -> (String, tokio::task::JoinHandle<String>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/ping/lockdown", l.local_addr().unwrap());
    let got = tokio::spawn(async move {
        let (mut s, _) = l.accept().await.unwrap();
        let mut buf = vec![0; 4096];
        let n = s.read(&mut buf).await.unwrap();
        s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n")
            .await
            .unwrap();
        String::from_utf8_lossy(&buf[..n])
            .lines()
            .next()
            .unwrap_or_default()
            .to_string()
    });
    (url, got)
}

#[tokio::test]
async fn a_report_calls_the_monitor_and_is_kept_for_the_page() {
    let h = hub().await;
    watchdog(&h, 1, true).await;
    h.clock.advance(2 * HOUR);
    let (url, got) = monitor().await;
    let hb = Heartbeat::new(Some(url));
    assert_eq!(hb.host().as_deref(), Some("127.0.0.1"));
    let r = report(&h.state.engine, &hb, &reqwest::Client::new()).await;
    assert_eq!((r.problems.len(), r.error), (1, None));
    let line = got.await.unwrap();
    assert!(
        line.starts_with("GET /ping/lockdown?state=fail&message=Grafana+watchdog"),
        "{line}"
    );
    assert_eq!(hb.last().unwrap().problems, r.problems);
}

#[tokio::test]
async fn a_monitor_that_cant_be_reached_is_kept_as_the_error() {
    let h = hub().await;
    let hb = Heartbeat::new(Some("http://127.0.0.1:9/ping".into()));
    let r = report(&h.state.engine, &hb, &reqwest::Client::new()).await;
    assert!(r.problems.is_empty());
    assert!(r.error.is_some());
}
