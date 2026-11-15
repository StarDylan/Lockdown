//! `POST /api/v1/alarms` and `/resolve` through the router (D61).

use super::tests::{app, call};
use axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn raise_repeat_then_resolve_by_key() {
    let (app, _w, token) = app().await;
    let body = json!({"title": "Garage door open", "level": "p-medium", "key": "garage",
        "person": "sam", "policy": "household", "description": "Open for 10 minutes"});
    let (code, a) = call(&app, "POST", "/api/v1/alarms", &token, Some(body.clone())).await;
    assert_eq!(code, StatusCode::CREATED);
    assert_eq!(
        (a["drill"].as_bool(), a["source"].as_str()),
        (Some(false), Some("api"))
    );
    assert_eq!(a["level"]["code"], "P-medium");
    assert_eq!(a["person"], "sam");
    assert!(a["actions"].as_array().unwrap().contains(&json!("resolve")));
    let id = a["id"].clone();

    // Repeating is harmless: 200 and the same alarm.
    let (code, again) = call(&app, "POST", "/api/v1/alarms", &token, Some(body)).await;
    assert_eq!((code, &again["id"]), (StatusCode::OK, &id));

    let (_, status) = call(&app, "GET", "/api/v1/status", &token, None).await;
    assert_eq!(
        (status["level"].as_str(), status["drill"].as_bool()),
        (Some("P-medium"), Some(false))
    );

    let done = json!({"title": "Garage door open", "key": "garage", "resolved": true});
    let (code, a) = call(&app, "POST", "/api/v1/alarms", &token, Some(done.clone())).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        (a["state"].as_str(), a["resolved_by"].as_str()),
        (Some("resolved"), Some("api"))
    );
    let (code, _) = call(&app, "POST", "/api/v1/alarms", &token, Some(done)).await;
    assert_eq!(code, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn resolve_by_id_and_bad_bodies() {
    let (app, w, token) = app().await;
    let (_, a) = call(
        &app,
        "POST",
        "/api/v1/alarms",
        &token,
        Some(json!({"title": "Sump pump", "level": "e"})),
    )
    .await;
    let id = a["id"].as_i64().unwrap();
    let (code, a) = call(
        &app,
        "POST",
        &format!("/api/v1/alarms/{id}/resolve"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        (code, a["state"].as_str()),
        (StatusCode::OK, Some("resolved"))
    );

    // Grafana's alarms are Grafana's to resolve.
    let g = w
        .fire(&[("alertname", "Leak"), ("severity", "p-high")])
        .await;
    let (code, _) = call(
        &app,
        "POST",
        &format!("/api/v1/alarms/{g}/resolve"),
        &token,
        None,
    )
    .await;
    assert_eq!(code, StatusCode::CONFLICT);

    for body in [
        json!({"title": "", "level": "p-high"}),
        json!({"title": "x"}),
        json!({"title": "x", "level": "p9"}),
        json!({"title": "x", "level": "p-high", "policy": "nope"}),
        json!({"title": "x", "level": "p-high", "person": "nobody"}),
        json!({"title": "x", "level": "p-high", "kind": "sometimes"}),
        json!({"title": "x", "level": "p-high", "colour": "red"}),
        json!({"title": "x", "resolved": true}),
    ] {
        let (code, err) = call(&app, "POST", "/api/v1/alarms", &token, Some(body.clone())).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{body} gave {err}");
    }
}
