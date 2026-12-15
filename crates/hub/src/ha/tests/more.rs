//! Connecting, the entities' snapshot and events, actions that go wrong,
//! and what each kind of contact method is sent.

use super::*;
use crate::engine::{Actor, Notice, NoticeEvent};
use crate::ha::send::call_for;
use crate::model::Urgency;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};

async fn connect(h: &Hub, token: &str) -> (StatusCode, Value) {
    let req = Request::post("/api/v2/ha/connect")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "token": token }).to_string()))
        .unwrap();
    let r = h.send(req).await;
    (r.status, serde_json::from_str(&r.body).unwrap())
}

#[tokio::test]
async fn a_connection_token_is_swapped_once_for_a_long_lived_one() {
    let h = hub().await;
    let db = &h.state.engine.db;
    let setup = db::new_setup_token(db, h.state.engine.now()).await.unwrap();
    let (status, body) = connect(&h, "ldha_setup_wrong").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("Integrations page"));

    let (status, body) = connect(&h, &setup).await;
    assert_eq!(status, StatusCode::OK);
    let long = body["token"].as_str().unwrap().to_string();
    assert!(long.starts_with("ldha_"));
    assert!(db::ha_token_ok(db, &long).await.unwrap());
    assert!(!db::ha_token_ok(db, &setup).await.unwrap());
    assert!(db::ha_link(db).await.unwrap().linked);

    let (status, _) = connect(&h, &setup).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "used once");
    db::unlink_ha(db).await.unwrap();
    assert!(!db::ha_token_ok(db, &long).await.unwrap());
}

#[tokio::test]
async fn the_entities_follow_every_incident() {
    let (h, _, _) = ready().await;
    let e = h.state.engine.clone();
    tokio::spawn(crate::ha::follow(e.clone(), h.state.ha.clone()));
    tokio::time::sleep(Duration::from_millis(50)).await;
    let ha = FakeHa::connect(&h.state);
    let ev = crate::engine::Event::trigger("Freezer above -10 °F");
    let n = e
        .ingest(&h.service, None, ev)
        .await
        .unwrap()
        .incident
        .unwrap();
    let Out::Incident { event, incident } = ha
        .wait("a triggered event", |o| {
            matches!(
                o,
                Out::Incident {
                    event: "triggered",
                    ..
                }
            )
        })
        .await
    else {
        unreachable!()
    };
    assert_eq!((event, incident.number), ("triggered", n));
    let Out::Snapshot(s) = ha
        .wait(
            "a snapshot",
            |o| matches!(o, Out::Snapshot(s) if s.triggered == 1),
        )
        .await
    else {
        unreachable!()
    };
    assert_eq!((s.open, s.highest_urgency, s.worst), (1, "urgent", Some(n)));
    assert_eq!(s.services[0].name, "Appliances");
    assert!(s.services[0].triggered);

    let dylan = db::people(&e.db).await.unwrap().remove(0);
    e.acknowledge(&[n], &Actor::Person(dylan.clone()), "")
        .await
        .unwrap();
    ha.wait("an acknowledged event", |o| {
        matches!(
            o,
            Out::Incident {
                event: "acknowledged",
                ..
            }
        )
    })
    .await;
    e.resolve(&[n], &Actor::Person(dylan), "").await.unwrap();
    ha.wait("a resolved event", |o| {
        matches!(
            o,
            Out::Incident {
                event: "resolved",
                ..
            }
        )
    })
    .await;
    ha.wait(
        "an empty snapshot",
        |o| matches!(o, Out::Snapshot(s) if s.open == 0 && s.highest_urgency == "none"),
    )
    .await;
}

#[tokio::test]
async fn actions_explain_what_went_wrong() {
    let (h, _, _) = ready().await;
    let ha = FakeHa::connect(&h.state);
    let error = |o: Out| match o {
        Out::ActionResult {
            ok: false, error, ..
        } => error.unwrap(),
        o => panic!("expected an error: {o:?}"),
    };
    let o = act(
        &h,
        &ha,
        1,
        json!({"service": "Garage", "title": "Door open"}),
    )
    .await;
    assert_eq!(error(o), "there's no Lockdown service called \"Garage\"");
    let o = act(&h, &ha, 2, json!({"service": "Appliances"})).await;
    assert!(error(o).contains("title"));
    let o = act(
        &h,
        &ha,
        3,
        json!({"action": "trigger", "title": "No service"}),
    )
    .await;
    assert_eq!(
        error(o),
        "service is needed: a Lockdown service's name or ID"
    );

    // By service ID, then acknowledged and resolved by number or dedup.
    let data = json!({"service": h.service.id, "title": "Door open", "dedup": "door"});
    let Out::ActionResult { answer, .. } = act(&h, &ha, 4, data).await else {
        unreachable!()
    };
    let n = answer["incident"].as_i64().unwrap();
    let o = act(&h, &ha, 5, json!({"action": "acknowledge", "incident": n})).await;
    let Out::ActionResult {
        ok: true, answer, ..
    } = o
    else {
        panic!("{o:?}")
    };
    assert_eq!(answer["result"], "acknowledge");
    let data = json!({"action": "resolve", "service": "Appliances", "dedup": "door"});
    let Out::ActionResult {
        ok: true, answer, ..
    } = act(&h, &ha, 6, data).await
    else {
        unreachable!()
    };
    assert_eq!(answer["result"], "resolved");
    let i = db::incident(&h.state.engine.db, n).await.unwrap().unwrap();
    assert_eq!(i.status, "resolved");
    let integrations = db::integrations(&h.state.engine.db, Some(h.service.id))
        .await
        .unwrap();
    assert_eq!(
        integrations.len(),
        1,
        "one Home Assistant integration, made once"
    );
}

fn notice(event: NoticeEvent, style: &str) -> Notice {
    Notice {
        event,
        incident: 1041,
        title: "Freezer above -10 °F".into(),
        service: "Appliances".into(),
        urgency: Urgency::Low,
        created_at: 0,
        url: "http://hub.test/incidents/1041".into(),
        person: "Dylan".into(),
        style: style.into(),
    }
}

fn method(kind: MethodKind, address: &str) -> db::ContactMethod {
    db::ContactMethod {
        id: 7,
        person_id: 1,
        kind: kind.as_str().into(),
        name: "x".into(),
        address: address.into(),
        created_at: 0,
        last_used_at: None,
    }
}

#[test]
fn each_kind_of_contact_method_gets_its_own_call() {
    let phone = method(MethodKind::Push, "notify.mobile_app_dylans_iphone");
    let (_, quiet) = call_for(&phone, &notice(NoticeEvent::Triggered, "quiet")).unwrap();
    assert_eq!(
        quiet["data"]["push"],
        json!({"interruption-level": "passive"})
    );
    assert_eq!(quiet["title"], "Can wait · Appliances · #1041");

    let tv = method(MethodKind::Notify, "notify.living_room_tv");
    let (service, data) = call_for(&tv, &notice(NoticeEvent::Triggered, "message")).unwrap();
    assert_eq!(service, "notify.living_room_tv");
    assert_eq!(
        data,
        json!({"message": "Freezer above -10 °F", "title": "Can wait · Appliances · #1041"})
    );
    assert_eq!(call_for(&tv, &notice(NoticeEvent::Resolved, "")), None);

    let lights = method(MethodKind::Script, "script.flash_kitchen_red");
    let (service, data) = call_for(&lights, &notice(NoticeEvent::Resolved, "run")).unwrap();
    assert_eq!(service, "script.turn_on");
    assert_eq!(data["entity_id"], "script.flash_kitchen_red");
    assert_eq!(data["variables"]["event"], "resolved");
    assert_eq!(data["variables"]["number"], 1041);
    assert_eq!(data["variables"]["urgency"], "low");
}

#[test]
fn a_resolved_rule_sends_its_own_message() {
    let told = notice(NoticeEvent::ResolvedNotice, "quiet");
    let phone = method(MethodKind::Push, "notify.mobile_app_dylans_iphone");
    let (_, push) = call_for(&phone, &told).unwrap();
    assert_eq!(push["title"], "Resolved · Appliances · #1041");
    assert_eq!(push["data"]["tag"], "lockdown-1041");
    assert_eq!(push["data"]["push"]["interruption-level"], "passive");
    assert_eq!(push["data"]["actions"].as_array().unwrap().len(), 1);

    let tv = method(MethodKind::Notify, "notify.living_room_tv");
    let (_, msg) = call_for(&tv, &told).unwrap();
    assert_eq!(msg["title"], "Resolved · Appliances · #1041");

    let lights = method(MethodKind::Script, "script.lights_back");
    let (_, data) = call_for(&lights, &told).unwrap();
    assert_eq!(data["variables"]["event"], "resolved_notice");
}
