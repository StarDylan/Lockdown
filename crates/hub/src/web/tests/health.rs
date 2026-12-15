//! Resolved rules on the person's page, and the health check's settings
//! and card (V59 to V61).

use super::*;
use crate::time::HOUR;

#[tokio::test]
async fn a_resolved_rule_is_added_from_its_own_list() {
    let h = hub().await;
    let page = h.get("/people/2", &h.member).await.body;
    assert!(page.contains("rules-resolved"), "a Resolved list");
    assert!(page.contains("On resolve"));
    let form = h
        .get("/people/2/rules/new?urgency=resolved", &h.member)
        .await;
    assert!(form.body.contains(r#"<option value="resolved" selected>"#));
    // A delay, repeats and a desktop style other than a banner are dropped.
    let r = h
        .post(
            "/people/2/rules/new",
            &h.member,
            "urgency=resolved&target=every:desktop&style_desktop=takeover&delay=5&repeats=1&repeat=3",
        )
        .await;
    assert_eq!(r.location, "/people/2");
    let rules = db::rules(&h.state.engine.db, 2, Some(crate::model::Level::Resolved))
        .await
        .unwrap();
    let r = rules.last().unwrap();
    assert_eq!(
        (r.delay_min, r.repeat_min, r.style.as_str()),
        (0, 0, "banner")
    );
    assert_eq!(r.summary(), "Resolved incidents");
}

#[tokio::test]
async fn admins_set_how_often_an_integration_should_send() {
    let h = hub().await;
    let db = &h.state.engine.db;
    let (id, _) = db::create_integration(db, h.service.id, "Grafana watchdog", "grafana", 0)
        .await
        .unwrap();
    let path = format!("/integrations/{id}/watch");
    let form = "expect_every_hours=2&heartbeat_only=1";
    assert_eq!(
        h.post(&path, &h.member, form).await.status,
        StatusCode::FORBIDDEN
    );
    let bad = h.post(&path, &h.admin, "expect_every_hours=1000").await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let r = h.post(&path, &h.admin, form).await;
    assert_eq!(r.location, format!("/integrations/{id}"));
    let i = db::integration(db, id).await.unwrap().unwrap();
    assert_eq!((i.expect_every_hours, i.heartbeat_only), (2, true));

    let guide = h.get(&format!("/integrations/{id}"), &h.admin).await.body;
    assert!(guide.contains("Know when Grafana is down"));
    assert!(guide.contains("vector(1)"));
    let list = h
        .get(
            &format!("/services/{}/integrations", h.service.id),
            &h.admin,
        )
        .await
        .body;
    assert!(list.contains("Heartbeats only, expected every 2 hours"));
    assert!(list.contains("Gone quiet"), "made at 0, so long overdue");

    // Leaving it empty turns it off.
    h.post(&path, &h.admin, "expect_every_hours=").await;
    let i = db::integration(db, id).await.unwrap().unwrap();
    assert_eq!((i.expect_every_hours, i.heartbeat_only), (0, false));
}

#[tokio::test]
async fn the_integrations_page_shows_the_health_check() {
    let h = hub().await;
    let page = h.get("/integrations", &h.member).await.body;
    assert!(page.contains("Health check") && page.contains("All well"));
    assert!(page.contains("Set <code>LOCKDOWN_HEARTBEAT_URL</code>"));
    let db = &h.state.engine.db;
    let now = h.state.engine.now();
    let (id, _) = db::create_integration(db, h.service.id, "Watchdog", "grafana", now)
        .await
        .unwrap();
    db::set_integration_watch(db, id, 1, true).await.unwrap();
    h.clock.advance(2 * HOUR);
    let page = h.get("/integrations", &h.member).await.body;
    assert!(page.contains("1 problem"), "{page}");
    assert!(page.contains("Watchdog on Appliances hasn"), "{page}");
}
