//! The API end to end: through the router, against the fake Grafana and
//! Home Assistant from `engine_tests`.

use crate::db;
use crate::engine_tests::{world, World};
use crate::web::{router, AppState};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

async fn app() -> (Router, World, String) {
    let w = world().await;
    let sync = Arc::new(crate::sync::Sync {
        engine: w.engine.clone(),
        grafana: w.grafana.clone(),
        hub_url: "http://hub:8080".into(),
        webhook_secret: "secret".into(),
        status: Default::default(),
    });
    let state = Arc::new(AppState {
        engine: w.engine.clone(),
        sync,
        ha: Default::default(),
        mqtt_connected: Default::default(),
        grafana_configured: true,
        webhook_secret: "secret".into(),
        public_url: "http://hub:8080".into(),
        oidc: None,
        logins: Default::default(),
        devices: Default::default(),
    });
    let (_, token) = db::create_api_token(&w.engine.db, "sam", "test", 0)
        .await
        .unwrap();
    (router(state), w, token)
}

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path);
    if !token.is_empty() {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let req = match body {
        Some(b) => req
            .header("content-type", "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn needs_a_valid_token() {
    let (app, w, token) = app().await;
    let (code, body) = call(&app, "GET", "/api/v1/status", "", None).await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
    assert!(body["error"].as_str().unwrap().contains("Bearer"));
    let (code, _) = call(&app, "GET", "/api/v1/status", "ldk_nope", None).await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);

    let (code, me) = call(&app, "GET", "/api/v1/me", &token, None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(me["id"], "sam");
    assert_eq!(me["admin"], false);

    // Revoked: refused straight away.
    let id = db::api_tokens(&w.engine.db, Some("sam")).await.unwrap()[0].id;
    db::delete_api_token(&w.engine.db, id).await.unwrap();
    let (code, _) = call(&app, "GET", "/api/v1/me", &token, None).await;
    assert_eq!(code, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn drill_then_ack_then_all_clear() {
    let (app, w, token) = app().await;
    let (code, status) = call(&app, "GET", "/api/v1/status", &token, None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(status["level"], Value::Null);

    let (code, a) = call(
        &app,
        "POST",
        "/api/v1/drills",
        &token,
        Some(json!({"level": "p1"})),
    )
    .await;
    assert_eq!(code, StatusCode::CREATED);
    assert_eq!(a["drill"], true);
    assert_eq!(a["level"]["code"], "P1");
    assert_eq!(a["state"], "triggered");
    let id = a["id"].as_i64().unwrap();
    assert_eq!(a["url"], format!("http://hub:8080/alarms/{id}"));

    let (_, status) = call(&app, "GET", "/api/v1/status", &token, None).await;
    assert_eq!(status["level"], "P1");
    assert_eq!(status["alarms"][0]["id"], id);

    // Snoozing needs an ack first: the engine's rules, as a 409.
    let path = |a: &str| format!("/api/v1/alarms/{id}/{a}");
    let (code, err) = call(&app, "POST", &path("snooze"), &token, None).await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert!(err["error"].as_str().unwrap().contains("acknowledged"));

    let (code, a) = call(&app, "POST", &path("ack"), &token, None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(a["state"], "acknowledged");
    assert_eq!(a["acks"][0]["person"], "sam");
    assert!(!a["actions"].as_array().unwrap().contains(&json!("ack")));

    let (code, _) = call(
        &app,
        "POST",
        &path("snooze"),
        &token,
        Some(json!({"minutes": 0})),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    let (code, _) = call(
        &app,
        "POST",
        &path("all-clear"),
        &token,
        Some(json!({"reason": "bored"})),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);

    let (code, a) = call(
        &app,
        "PUT",
        &path("note"),
        &token,
        Some(json!({"note": "Test run"})),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(a["note"], "Test run");

    let (code, a) = call(
        &app,
        "POST",
        &path("all-clear"),
        &token,
        Some(json!({"reason": "fixed"})),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(a["state"], "resolved");
    assert_eq!(a["resolved_by"], "all_clear");

    // The timeline says it was Sam, from the API, with the token's name.
    let (_, full) = call(&app, "GET", &format!("/api/v1/alarms/{id}"), &token, None).await;
    let ack = full["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "ack")
        .unwrap();
    assert_eq!(ack["person"], "sam");
    assert_eq!(ack["text"], "acknowledged from API (test).");

    let (_, list) = call(&app, "GET", "/api/v1/alarms", &token, None).await;
    assert!(list["alarms"].as_array().unwrap().is_empty());
    let (_, list) = call(&app, "GET", "/api/v1/alarms?resolved=true", &token, None).await;
    assert_eq!(list["alarms"][0]["id"], id);
    // A drill never touches Grafana's silences.
    assert!(w.grafana.silences.lock().unwrap().is_empty());
}

#[tokio::test]
async fn cant_raise_a_real_alarm_or_reach_a_bad_target() {
    let (app, _w, token) = app().await;
    // Grafana-first: no endpoint makes an alarm except drills.
    let (code, _) = call(
        &app,
        "POST",
        "/api/v1/alarms",
        &token,
        Some(json!({"title": "x"})),
    )
    .await;
    assert_eq!(code, StatusCode::METHOD_NOT_ALLOWED);
    let (code, _) = call(
        &app,
        "POST",
        "/api/v1/drills",
        &token,
        Some(json!({"level": "p9"})),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    let (code, _) = call(
        &app,
        "POST",
        "/api/v1/drills",
        &token,
        Some(json!({"level": "p3", "policy": "nope"})),
    )
    .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    let (code, _) = call(&app, "POST", "/api/v1/alarms/999/ack", &token, None).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    let (code, _) = call(&app, "POST", "/api/v1/alarms/1/explode", &token, None).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    let (code, err) = call(&app, "GET", "/api/v1/nothing", &token, None).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert_eq!(err["error"], "no such API endpoint");

    let (_, p) = call(&app, "GET", "/api/v1/policies", &token, None).await;
    assert!(p["policies"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["slug"] == "household"));
    let (_, p) = call(&app, "GET", "/api/v1/people", &token, None).await;
    assert_eq!(p["people"].as_array().unwrap().len(), 2);
}
