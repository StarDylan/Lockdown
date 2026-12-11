//! Pairing a computer through the hub page (D47) and unpairing it.

use super::pair;
use crate::agents::link::challenge_of;
use crate::db;
use crate::web::tests::hub;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::{json, Value};

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

fn link_query() -> String {
    format!(
        "name=Sam%27s+PC&os=windows&port=53682&state=xyz&challenge={}",
        challenge_of(VERIFIER)
    )
}

async fn swap(h: &crate::web::tests::Hub, code: &str) -> (StatusCode, Value) {
    let body = json!({"code": code, "verifier": VERIFIER}).to_string();
    let req = Request::post("/devices/token")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap();
    let r = h.send(req).await;
    (
        r.status,
        serde_json::from_str(&r.body).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn a_computer_pairs_once_and_becomes_a_desktop_contact_method() {
    let h = hub().await;
    let r = h
        .get(&format!("/devices/link?{}", link_query()), &h.member)
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("Pair this computer") && r.body.contains("Sam&#39;s PC"));
    assert!(
        !r.body.contains("Whose computer"),
        "only admins pick the person"
    );
    // The browser itself must follow the redirect to the agent (htmx's
    // request would be refused by the agent as cross-site).
    assert!(r
        .body
        .contains(r#"action="/devices/link" hx-boost="false""#));
    let bad = h.get("/devices/link?port=1", &h.member).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);

    let r = h.post("/devices/link", &h.member, &link_query()).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let back = url::Url::parse(&r.location).unwrap();
    assert_eq!(back.host_str(), Some("127.0.0.1"));
    assert_eq!(back.port(), Some(53682));
    let q: std::collections::HashMap<_, _> = back.query_pairs().into_owned().collect();
    assert_eq!(q["state"], "xyz");
    let boosted = Request::post("/devices/link")
        .header(header::COOKIE, format!("lockdown_session={}", h.member))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("hx-request", "true")
        .body(Body::from(link_query()))
        .unwrap();
    let r2 = h.send(boosted).await;
    assert_eq!(r2.status, StatusCode::OK);
    assert!(
        r2.location.starts_with("http://127.0.0.1:53682/"),
        "{}",
        r2.location
    );

    let (status, body) = swap(&h, &q["code"]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let token = body["token"].as_str().unwrap();
    let db = &h.state.engine.db;
    let d = db::device_by_token(db, token).await.unwrap().unwrap();
    assert_eq!(
        (d.name.as_str(), d.person_name.as_str()),
        ("Sam's PC", "Sam")
    );
    assert_eq!(d.id, body["device_id"]);
    let (again, _) = swap(&h, &q["code"]).await;
    assert_eq!(again, StatusCode::BAD_REQUEST, "a code works once");

    let methods = db::contact_methods(db, d.person_id).await.unwrap();
    assert_eq!(methods.len(), 1);
    assert_eq!(
        (methods[0].kind.as_str(), methods[0].address.as_str()),
        ("desktop", d.id.as_str())
    );
    let page = h.get(&format!("/people/{}", d.person_id), &h.member).await;
    assert!(page.body.contains("Never connected") && page.body.contains("Unpair"));
    let pair = h
        .get(&format!("/people/{}/pair", d.person_id), &h.member)
        .await;
    assert!(pair.body.contains("http://hub.test") && pair.body.contains("Sam&#39;s PC"));

    // Unpairing removes the contact method and the token stops working.
    let path = format!("/people/{}/methods/{}/delete", d.person_id, methods[0].id);
    let r = h.post(&path, &h.member, "").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(db::device_by_token(db, token).await.unwrap().is_none());
    assert!(db::contact_methods(db, d.person_id)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn an_admin_can_pair_a_computer_for_someone_else_and_members_cant() {
    let h = hub().await;
    let db = &h.state.engine.db;
    let people = db::people(db).await.unwrap();
    let (dylan, sam) = (people[0].id, people[1].id);
    let r = h
        .get(&format!("/devices/link?{}", link_query()), &h.admin)
        .await;
    assert!(r.body.contains("Whose computer"));
    let form = format!("{}&person={sam}", link_query());
    let r = h.post("/devices/link", &h.admin, &form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let form = format!("{}&person={dylan}", link_query());
    let r = h.post("/devices/link", &h.member, &form).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let (_, token) = pair(&h, sam, "Sam's PC").await;
    let req = Request::get("/ws/agent")
        .header(header::AUTHORIZATION, "Bearer nope")
        .body(Body::empty())
        .unwrap();
    assert_eq!(h.send(req).await.status, StatusCode::UNAUTHORIZED);
    assert!(db::device_by_token(db, &token).await.unwrap().is_some());
}

#[tokio::test]
async fn desktops_cant_be_typed_in() {
    let h = hub().await;
    let sam = db::people(&h.state.engine.db).await.unwrap()[1].id;
    let path = format!("/people/{sam}/methods/new");
    let r = h.post(&path, &h.member, "kind=desktop&name=Mac").await;
    assert!(r.body.contains("pairing the computer"), "{}", r.body);
}
