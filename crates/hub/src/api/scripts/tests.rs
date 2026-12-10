//! The scripts API: tokens, reading incidents and acting on them.

use crate::db;
use crate::model::Status;
use crate::web::tests::{hub, Hub, Reply};
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::{json, Value};

/// A token for Dylan (`admin`) or Sam.
async fn token(h: &Hub, admin: bool) -> String {
    let id = if admin { 1 } else { 2 };
    let p = db::person(&h.state.engine.db, id).await.unwrap().unwrap();
    assert_eq!(p.name, if admin { "Dylan" } else { "Sam" });
    db::create_api_token(&h.state.engine.db, p.id, "laptop script", 0)
        .await
        .unwrap()
        .1
}

async fn call(h: &Hub, method: &str, path: &str, tok: Option<&str>, body: &str) -> (Reply, Value) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = tok {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let r = h
        .send(req.body(Body::from(body.to_string())).unwrap())
        .await;
    let v = serde_json::from_str(&r.body).unwrap_or(Value::Null);
    (r, v)
}

#[tokio::test]
async fn a_token_is_needed_and_says_who_it_is() {
    let h = hub().await;
    let (r, v) = call(&h, "GET", "/api/v2/incidents", None, "").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert!(v["error"].as_str().unwrap().contains("Bearer"));
    let (r, _) = call(&h, "GET", "/api/v2/incidents", Some("ldk_nope"), "").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // An integration key isn't a personal token.
    let key = db::create_integration(&h.state.engine.db, h.service.id, "Script", "api", 0)
        .await
        .unwrap()
        .1;
    let (r, _) = call(&h, "GET", "/api/v2/me", Some(&key), "").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    let t = token(&h, false).await;
    assert!(t.starts_with("ldk_"));
    let (r, v) = call(&h, "GET", "/api/v2/me", Some(&t), "").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        (v["name"].clone(), v["is_admin"].clone()),
        (json!("Sam"), json!(false))
    );
    let used = db::api_tokens(&h.state.engine.db, 2).await.unwrap();
    assert_eq!(used[0].last_used_at, Some(h.state.engine.now()));
}

#[tokio::test]
async fn lists_open_incidents_and_filters() {
    let h = hub().await;
    let t = token(&h, true).await;
    let a = h.incident("Freezer warm").await;
    let b = h.incident("Washer leak").await;
    let dylan = db::person(&h.state.engine.db, 1).await.unwrap().unwrap();
    h.state
        .engine
        .resolve(&[b], &crate::engine::Actor::Person(dylan), "")
        .await
        .unwrap();

    let (r, v) = call(&h, "GET", "/api/v2/incidents", Some(&t), "").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let list = v["incidents"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["number"], json!(a));
    assert_eq!(list[0]["status"], json!("triggered"));
    assert_eq!(list[0]["service"]["name"], json!("Appliances"));
    assert_eq!(
        list[0]["url"],
        json!(format!("http://hub.test/incidents/{a}"))
    );
    assert!(list[0]["created_at"].as_str().unwrap().ends_with('Z'));

    let (_, v) = call(&h, "GET", "/api/v2/incidents?status=any", Some(&t), "").await;
    assert_eq!(v["incidents"].as_array().unwrap().len(), 2);
    let (_, v) = call(&h, "GET", "/api/v2/incidents?status=resolved", Some(&t), "").await;
    assert_eq!(v["incidents"][0]["number"], json!(b));
    let (r, v) = call(&h, "GET", "/api/v2/incidents?status=gone", Some(&t), "").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("gone"));
    let (r, _) = call(&h, "GET", "/api/v2/incidents?limit=lots", Some(&t), "").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    let (_, v) = call(&h, "GET", &format!("/api/v2/incidents/{a}"), Some(&t), "").await;
    assert_eq!(v["alerts"][0]["title"], json!("Freezer warm"));
    assert!(!v["timeline"].as_array().unwrap().is_empty());
    let (r, _) = call(&h, "GET", "/api/v2/incidents/999", Some(&t), "").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let (_, v) = call(&h, "GET", "/api/v2/services", Some(&t), "").await;
    assert_eq!(v["services"][0]["name"], json!("Appliances"));
}

#[tokio::test]
async fn acts_as_the_tokens_person() {
    let h = hub().await;
    let t = token(&h, false).await;
    let n = h.incident("Freezer warm").await;
    let path = |a: &str| format!("/api/v2/incidents/{n}/{a}");

    let (r, v) = call(
        &h,
        "POST",
        &path("acknowledge"),
        Some(&t),
        r#"{"note": "on my way"}"#,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        (v["ok"].clone(), v["status"].clone()),
        (json!(true), json!("acknowledged"))
    );
    assert_eq!(v["acknowledged_by"], json!("Sam"));
    assert_eq!(h.status(n).await, Status::Acknowledged);

    // Acknowledging again changes nothing.
    let (r, v) = call(&h, "POST", &path("acknowledge"), Some(&t), "").await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert!(v["error"].as_str().unwrap().contains("acknowledged"));

    let (r, _) = call(&h, "POST", &path("snooze"), Some(&t), "").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let (r, v) = call(&h, "POST", &path("snooze"), Some(&t), r#"{"minutes": 60}"#).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert!(v["snoozed_until"].is_string());

    let (r, _) = call(
        &h,
        "POST",
        &path("notes"),
        Some(&t),
        r#"{"note": "door was open"}"#,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let (r, _) = call(&h, "POST", &path("notes"), Some(&t), "").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let (r, _) = call(&h, "POST", &path("delete"), Some(&t), "").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let (r, _) = call(&h, "POST", &path("resolve"), Some(&t), "{not json").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    let (r, _) = call(&h, "POST", &path("resolve"), Some(&t), "").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(h.status(n).await, Status::Resolved);
    let log = db::timeline(&h.state.engine.db, n).await.unwrap();
    assert!(log
        .iter()
        .any(|l| l.text.contains("door was open") && l.person_name.as_deref() == Some("Sam")));
    assert!(log
        .iter()
        .any(|l| l.kind == "resolved" && l.person_name.as_deref() == Some("Sam")));
}
