//! Deleting from the pages (V55): what's asked to confirm, who may, and
//! what's refused.

use super::*;

async fn sam_id(h: &Hub) -> i64 {
    let people = db::people(&h.state.engine.db).await.unwrap();
    people.iter().find(|p| p.name == "Sam").unwrap().id
}

#[tokio::test]
async fn a_service_with_history_asks_for_its_name() {
    let h = hub().await;
    let id = h.service.id;
    let n = h.incident("Freezer warm").await;
    let path = format!("/services/{id}/delete");
    assert_eq!(h.get(&path, &h.member).await.status, StatusCode::FORBIDDEN);
    let page = h.get(&path, &h.admin).await;
    assert!(page.body.contains(&format!(
        "Resolve its open incidents first: #{n} Freezer warm"
    )));
    assert!(!page.body.contains(r#"<button class="btn danger">"#));

    h.post(&format!("/incidents/{n}/resolve"), &h.admin, "")
        .await;
    let page = h.get(&path, &h.admin).await;
    assert!(page.body.contains("<b>1</b> incident"), "{}", page.body);
    assert!(page.body.contains("Type <b>Appliances</b> to confirm"));
    let r = h.post(&path, &h.admin, "confirm=appliances").await;
    assert!(r.body.contains("Type Appliances exactly"), "{}", r.body);
    assert!(db::service(&h.state.engine.db, id).await.unwrap().is_some());

    let r = h.post(&path, &h.admin, "confirm=Appliances").await;
    assert_eq!(
        (r.status, r.location.as_str()),
        (StatusCode::SEE_OTHER, "/services")
    );
    assert!(db::service(&h.state.engine.db, id).await.unwrap().is_none());
    assert_eq!(
        h.get(&format!("/incidents/{n}"), &h.admin).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn incidents_are_deleted_from_their_sheet_once_resolved() {
    let h = hub().await;
    let n = h.incident("Washer leak").await;
    let page = h.get(&format!("/incidents/{n}"), &h.admin).await;
    assert!(page.body.contains("Delete incident…"));
    let page = h.get(&format!("/incidents/{n}"), &h.member).await;
    assert!(!page.body.contains("Delete incident…"));

    let sheet = h.get(&format!("/incidents/{n}/delete"), &h.admin).await;
    assert!(sheet.body.contains(&format!("Resolve #{n} first")));
    let r = h
        .post(&format!("/incidents/{n}/delete"), &h.admin, "")
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    h.post(&format!("/incidents/{n}/resolve"), &h.admin, "")
        .await;
    let r = h
        .post(&format!("/incidents/{n}/delete"), &h.member, "")
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = h
        .post(&format!("/incidents/{n}/delete"), &h.admin, "")
        .await;
    assert_eq!(
        (r.status, r.location.as_str()),
        (StatusCode::SEE_OTHER, "/incidents")
    );
    assert!(db::incident(&h.state.engine.db, n).await.unwrap().is_none());
}

#[tokio::test]
async fn deleting_many_incidents_asks_for_the_count() {
    let h = hub().await;
    let mut ns = vec![];
    for i in 0..11 {
        ns.push(h.incident(&format!("Alert {i}")).await);
    }
    let by = crate::engine::Actor::Source("test".into());
    h.state.engine.resolve(&ns, &by, "").await.unwrap();
    let q: Vec<String> = ns.iter().map(|n| format!("n={n}")).collect();
    let q = q.join("&");
    let sheet = h.get(&format!("/incidents/act/delete?{q}"), &h.admin).await;
    assert!(
        sheet.body.contains("Type <b>11</b> to confirm"),
        "{}",
        sheet.body
    );
    let r = h
        .post(
            "/incidents/act/delete",
            &h.admin,
            &format!("{q}&confirm=10"),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = h
        .post(
            "/incidents/act/delete",
            &h.admin,
            &format!("{q}&confirm=11"),
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    assert!(db::incident(&h.state.engine.db, ns[0])
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn admins_delete_other_people_but_not_themselves() {
    let h = hub().await;
    let sam = sam_id(&h).await;
    let page = h.get(&format!("/people/{sam}"), &h.admin).await;
    assert!(page.body.contains("Delete person…"));
    let confirm = h.get(&format!("/people/{sam}/delete"), &h.admin).await;
    assert!(
        confirm
            .body
            .contains("Incident timelines keep what they did"),
        "{}",
        confirm.body
    );
    assert_eq!(
        h.post(&format!("/people/{sam}/delete"), &h.member, "")
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let me = db::people(&h.state.engine.db).await.unwrap()[0].id;
    let r = h.post(&format!("/people/{me}/delete"), &h.admin, "").await;
    assert!(r.body.contains("delete yourself"), "{}", r.body);
    let r = h.post(&format!("/people/{sam}/delete"), &h.admin, "").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    // Sam's session went with them.
    assert_ne!(h.get("/incidents", &h.member).await.status, StatusCode::OK);
}

#[tokio::test]
async fn anyone_deletes_a_window_and_what_it_held_back() {
    let h = hub().await;
    let form = format!("service={}&starts=now&length=1&unit=h", h.service.id);
    h.post("/maintenance/new", &h.member, &form).await;
    let e = &h.state.engine;
    let out = e
        .ingest(&h.service, None, Event::trigger("Fridge off"))
        .await
        .unwrap();
    assert_eq!(out.result, Outcome::Suppressed);
    let (open, _) = db::windows(&e.db, e.now()).await.unwrap();
    let list = h.get("/maintenance", &h.member).await;
    assert!(list.body.contains("and the 1 alerts it held back"));
    let r = h
        .post(
            &format!("/maintenance/{}/delete", open[0].id),
            &h.member,
            "",
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(db::window(&e.db, open[0].id).await.unwrap().is_none());
    let held: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM suppressed_alerts")
        .fetch_one(&e.db)
        .await
        .unwrap();
    assert_eq!(held, 0);
}
