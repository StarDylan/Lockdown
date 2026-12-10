//! Services, integrations, drills, health and metrics.

use super::*;

#[tokio::test]
async fn only_admins_change_setup() {
    let h = hub().await;
    let form = "name=Home+Safety&default_urgency=high&group_window_min=5";
    assert_eq!(
        h.post("/services/new", &h.member, form).await.status,
        StatusCode::FORBIDDEN
    );
    let r = h.post("/services/new", &h.admin, form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let svc = db::service_by_name(&h.state.engine.db, "home safety")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(svc.group_window_min, 5);
    let dup = h.post("/services/new", &h.admin, form).await;
    assert!(dup.body.contains("already a service called Home Safety."));

    let path = format!("/services/{}/settings", svc.id);
    h.post(
        &path,
        &h.admin,
        "name=Home+Safety&default_urgency=low&group_window_min=0",
    )
    .await;
    let svc = db::service(&h.state.engine.db, svc.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(svc.default_urgency, "low");
    let bad = h
        .post(
            &path,
            &h.admin,
            "name=x&default_urgency=low&group_window_min=99999",
        )
        .await;
    assert!(
        bad.body
            .contains("The grouping window is 0 to 1440 minutes."),
        "{}",
        bad.body
    );
}

#[tokio::test]
async fn an_integration_key_is_shown_once_and_works() {
    let h = hub().await;
    let path = format!("/services/{}/integrations", h.service.id);
    assert_eq!(
        h.post(&path, &h.member, "kind=grafana&name=").await.status,
        StatusCode::FORBIDDEN
    );
    let r = h.post(&path, &h.admin, "kind=grafana&name=").await;
    assert!(
        r.body.contains("Grafana is ready") && r.body.contains("/v2/enqueue"),
        "{}",
        r.body
    );
    let key = r
        .body
        .split("value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    assert!(key.starts_with("ld_") && key.len() == 35);

    let tab = h.get(&path, &h.member).await;
    assert!(!tab.body.contains(&key), "the full key never shows again");
    assert!(tab.body.contains(&key[..7]));
    assert!(h
        .get("/integrations", &h.member)
        .await
        .body
        .contains("Grafana"));

    let i = db::integration_by_key(&h.state.engine.db, &key)
        .await
        .unwrap()
        .unwrap();
    let rotated = h
        .post(&format!("/integrations/{}/rotate", i.id), &h.admin, "")
        .await;
    assert!(rotated.body.contains("The old key has stopped working."));
    assert!(db::integration_by_key(&h.state.engine.db, &key)
        .await
        .unwrap()
        .is_none());
    h.post(&format!("/integrations/{}/delete", i.id), &h.admin, "")
        .await;
    assert!(db::integrations(&h.state.engine.db, None)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn drills_and_manual_incidents_open_from_the_page() {
    let h = hub().await;
    let form = format!(
        "service={}&title=Smoke+in+the+garage&urgency=high&priority=P1&drill=1",
        h.service.id
    );
    let r = h.post("/incidents/new", &h.member, &form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let page = h.get(&r.location, &h.member).await;
    assert!(page.body.contains("DRILL: Smoke in the garage") && page.body.contains("badge drill"));
}

#[tokio::test]
async fn health_and_metrics() {
    let h = hub().await;
    h.incident("x").await;
    assert_eq!(h.get("/healthz", "").await.body, "ok");
    let m = h.get("/metrics", "").await.body;
    assert!(
        m.contains("lockdown_incidents_open{status=\"triggered\",urgency=\"high\"} 1"),
        "{m}"
    );
    assert!(m.contains("lockdown_agents_connected 0"), "{m}");
    assert!(!m.contains("lockdown_backup"), "{m}");
    let ran = crate::backup::LastRun {
        ran_at: 1_765_000_000_000,
        file: Some("lockdown-2025-12-06.db".into()),
        error: None,
    };
    crate::backup::save(&h.state.engine.db, &ran).await.unwrap();
    let m = h.get("/metrics", "").await.body;
    assert!(
        m.contains("lockdown_backup_last_success_timestamp_seconds 1765000000"),
        "{m}"
    );
    let page = h.get("/integrations", &h.member).await.body;
    assert!(
        page.contains("lockdown-2025-12-06.db in /data/backups"),
        "{page}"
    );
    let css = h.get("/static/app.css", "").await;
    assert!(css.body.contains("--brand"));
}

#[tokio::test]
async fn adding_an_integration_starts_from_buttons() {
    let h = hub().await;
    let new = format!("/services/{}/integrations/new", h.service.id);
    assert_eq!(h.get(&new, &h.member).await.status, StatusCode::FORBIDDEN);
    let page = h.get(&new, &h.admin).await;
    assert!(page.body.contains("Add Grafana") && page.body.contains("Add Lockdown API"));
    let tab = h
        .get(
            &format!("/services/{}/integrations", h.service.id),
            &h.admin,
        )
        .await;
    assert!(tab.body.contains("+ Add integration") && !tab.body.contains("<select id=\"kind\""));
}

#[tokio::test]
async fn the_setup_guide_never_shows_the_whole_key() {
    let h = hub().await;
    let (id, key) =
        db::create_integration(&h.state.engine.db, h.service.id, "Washer script", "api", 0)
            .await
            .unwrap();
    let r = h.get(&format!("/integrations/{id}"), &h.member).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("Washer script setup guide") && r.body.contains(&key[..7]));
    assert!(!r.body.contains(&key));
    assert!(r.body.contains("Bearer &#60;integration key&#62;"));
    assert!(
        !r.body.contains("New key"),
        "only admins see New key and Delete"
    );
}
