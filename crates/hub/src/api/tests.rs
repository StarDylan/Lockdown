//! The trigger API's shapes and errors (api.md).

use crate::db;
use crate::model::Status;
use crate::web::tests::{hub, Hub, Reply};
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::{json, Value};

async fn key(h: &Hub, kind: &str) -> String {
    db::create_integration(&h.state.engine.db, h.service.id, "Washer script", kind, 0)
        .await
        .unwrap()
        .1
}

async fn post(h: &Hub, path: &str, auth: Option<&str>, body: impl Into<Body>) -> (Reply, Value) {
    let mut req = Request::post(path);
    if let Some(k) = auth {
        req = req.header(header::AUTHORIZATION, format!("Bearer {k}"));
    }
    let r = h.send(req.body(body.into()).unwrap()).await;
    let v = serde_json::from_str(&r.body).unwrap_or(Value::Null);
    (r, v)
}

#[tokio::test]
async fn json_with_a_header_key_opens_an_incident() {
    let h = hub().await;
    let k = key(&h, "api").await;
    let body = json!({"title": "Washer finished", "dedup": "washer", "urgency": "low", "priority": "p4", "details": {"cycle": "cotton"}});
    let (r, v) = post(&h, "/api/v2/alerts", Some(&k), body.to_string()).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(
        (v["ok"].clone(), v["result"].clone(), v["dedup"].clone()),
        (json!(true), json!("created"), json!("washer"))
    );
    assert_eq!(
        (v["urgency"].clone(), v["priority"].clone()),
        (json!("low"), json!("P4"))
    );
    let n = v["incident"].as_i64().unwrap();
    assert_eq!(
        v["incident_url"],
        json!(format!("http://hub.test/incidents/{n}"))
    );

    let (again, v2) = post(&h, "/api/v2/alerts", Some(&k), body.to_string()).await;
    assert_eq!(
        (again.status, v2["result"].clone()),
        (StatusCode::OK, json!("updated"))
    );

    let resolve = json!({"action": "resolve", "dedup_key": "washer"});
    let (_, v3) = post(
        &h,
        &format!("/api/v2/alerts/{k}"),
        None,
        resolve.to_string(),
    )
    .await;
    assert_eq!(v3["result"], json!("resolved"));
    assert_eq!(h.status(n).await, Status::Resolved);
    let i = db::integration_by_key(&h.state.engine.db, &k)
        .await
        .unwrap()
        .unwrap();
    assert!(i.last_event_at.is_some());
}

#[tokio::test]
async fn plain_text_with_the_key_in_the_path() {
    let h = hub().await;
    let k = key(&h, "api").await;
    let (r, v) = post(
        &h,
        &format!("/api/v2/alerts/{k}"),
        None,
        "Printer is out of paper",
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let i = db::incident(&h.state.engine.db, v["incident"].as_i64().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (i.title.as_str(), i.urgency.as_str()),
        ("Printer is out of paper", "high")
    );
    assert_eq!(i.source_name.as_deref(), Some("Washer script"));
}

#[tokio::test]
async fn errors_say_what_to_fix() {
    let h = hub().await;
    let k = key(&h, "api").await;
    let cases: [(Option<&str>, &str, StatusCode, &str); 7] = [
        (
            None,
            r#"{"title":"x"}"#,
            StatusCode::UNAUTHORIZED,
            "send the integration key as \"Authorization: Bearer <key>\" or at the end of the URL",
        ),
        (
            Some("ld_wrong"),
            r#"{"title":"x"}"#,
            StatusCode::FORBIDDEN,
            "that integration key isn't valid (it may have been deleted or rotated)",
        ),
        (
            Some(&k),
            r#"{"dedup":"x"}"#,
            StatusCode::BAD_REQUEST,
            "title is required to trigger an alert",
        ),
        (
            Some(&k),
            r#"{"title":"x","urgency":"urgent"}"#,
            StatusCode::BAD_REQUEST,
            "urgency must be \"high\" or \"low\", not \"urgent\"",
        ),
        (
            Some(&k),
            r#"{"action":"resolve"}"#,
            StatusCode::BAD_REQUEST,
            "dedup is required to resolve an alert",
        ),
        (
            Some(&k),
            r#"{"title": }"#,
            StatusCode::BAD_REQUEST,
            "the body isn't valid JSON: expected value at line 1 column 11",
        ),
        (
            Some(&k),
            "   ",
            StatusCode::BAD_REQUEST,
            "the body is empty: send JSON like {\"title\": \"…\"}, or the title as plain text",
        ),
    ];
    for (auth, body, status, msg) in cases {
        let (r, v) = post(&h, "/api/v2/alerts", auth, body.to_string()).await;
        assert_eq!(
            (r.status, v["error"].as_str().unwrap_or(&r.body)),
            (status, msg),
            "{body}"
        );
        assert_eq!(v["ok"], json!(false));
    }
    let (r, v) = post(&h, "/api/v2/alerts", Some(&k), "x".repeat(70 * 1024)).await;
    assert_eq!(
        (r.status, v["error"].clone()),
        (
            StatusCode::PAYLOAD_TOO_LARGE,
            json!("the body is over 64 KiB")
        )
    );
}

#[tokio::test]
async fn unsafe_links_are_dropped() {
    let h = hub().await;
    let k = key(&h, "api").await;
    let body = json!({"title": "x", "links": ["javascript:alert(1)", {"href": "https://grafana.lan/d/1", "text": "Panel"}]});
    let (_, v) = post(&h, "/api/v2/alerts", Some(&k), body.to_string()).await;
    let alerts = db::alerts_for(&h.state.engine.db, v["incident"].as_i64().unwrap())
        .await
        .unwrap();
    assert_eq!(
        alerts[0].links_json,
        r#"[{"href":"https://grafana.lan/d/1","text":"Panel"}]"#
    );
}

/// What Grafana's PagerDuty contact point sends, trimmed.
fn grafana(action: &str, key: &str) -> Value {
    json!({
        "routing_key": key,
        "dedup_key": "6d5d3a7e0f1b2c3d",
        "event_action": action,
        "payload": {
            "summary": "[FIRING:1] Freezer temperature (Appliances)",
            "source": "grafana.lan",
            "severity": "critical",
            "class": "default",
            "component": "Grafana",
            "group": "default",
            "custom_details": {"firing": "Value: 2.1", "num_firing": "1", "num_resolved": "0", "resolved": ""}
        },
        "images": [],
        "links": [{"href": "http://grafana.lan/alerting/list", "text": "External URL"}],
        "client": "Grafana",
        "client_url": "http://grafana.lan/"
    })
}

#[tokio::test]
async fn grafana_through_events_v2_opens_and_resolves() {
    let h = hub().await;
    let k = key(&h, "grafana").await;
    let (r, v) = post(&h, "/v2/enqueue", None, grafana("trigger", &k).to_string()).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    assert_eq!(
        (v["status"].clone(), v["dedup_key"].clone()),
        (json!("success"), json!("6d5d3a7e0f1b2c3d"))
    );
    let n = v["incident"].as_i64().unwrap();
    let i = db::incident(&h.state.engine.db, n).await.unwrap().unwrap();
    assert_eq!((i.urgency.as_str(), i.priority), ("high", Some(2)));
    let a = &db::alerts_for(&h.state.engine.db, n).await.unwrap()[0];
    assert_eq!(a.source, "grafana.lan");
    let details: Value = serde_json::from_str(&a.details_json).unwrap();
    assert_eq!(
        (details["component"].clone(), details["firing"].clone()),
        (json!("Grafana"), json!("Value: 2.1"))
    );
    assert!(a.links_json.contains("Grafana") && a.links_json.contains("External URL"));

    let (r, _) = post(&h, "/v2/enqueue", None, grafana("resolve", &k).to_string()).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert_eq!(h.status(n).await, Status::Resolved);
}

#[tokio::test]
async fn events_v2_errors_match_pagerduty() {
    let h = hub().await;
    let k = key(&h, "events_v2").await;
    let bad =
        json!({"routing_key": k, "event_action": "trigger", "payload": {"severity": "fatal"}});
    let (r, v) = post(&h, "/v2/enqueue", None, bad.to_string()).await;
    assert_eq!(
        (r.status, v["status"].clone()),
        (StatusCode::BAD_REQUEST, json!("invalid event"))
    );
    let errors: Vec<&str> = v["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap())
        .collect();
    assert_eq!(
        errors,
        [
            "'payload.summary' is missing",
            "'payload.severity' must be critical, error, warning or info, not \"fatal\""
        ]
    );
    let (_, v) = post(
        &h,
        "/v2/enqueue",
        None,
        json!({"routing_key": "ld_nope", "event_action": "trigger"}).to_string(),
    )
    .await;
    assert_eq!(
        v["errors"][0],
        json!("'routing_key' isn't a valid Lockdown integration key")
    );
    let (_, v) = post(
        &h,
        "/v2/enqueue",
        None,
        json!({"routing_key": k, "event_action": "resolve"}).to_string(),
    )
    .await;
    assert_eq!(
        v["errors"][0],
        json!("dedup is required to resolve an alert")
    );
}
