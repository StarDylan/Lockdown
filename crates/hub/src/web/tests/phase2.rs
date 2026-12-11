//! Phase 2's pages: triggering from the UI, policies, people, the incident
//! actions and maintenance.

use super::*;

/// Dylan is person 1, Sam person 2.
async fn ids(h: &Hub) -> (i64, i64) {
    let people = db::people(&h.state.engine.db).await.unwrap();
    let id = |n: &str| people.iter().find(|p| p.name == n).unwrap().id;
    (id("Dylan"), id("Sam"))
}

#[tokio::test]
async fn the_new_incident_page_opens_simply_or_sends_like_the_api() {
    let h = hub().await;
    let page = "/incidents/new";
    let r = h.get(page, &h.member).await;
    assert!(r.body.contains("The same call as code") && r.body.contains("import requests"));
    // Just a title and an urgency: the incident opens, as Sam.
    let sid = h.service.id;
    let form = format!("service={sid}&title=Water+on+the+floor&urgency=emergency");
    let r = h.post(page, &h.member, &form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let n: i64 = r
        .location
        .trim_start_matches("/incidents/")
        .parse()
        .unwrap();
    let i = db::incident(&h.state.engine.db, n).await.unwrap().unwrap();
    assert_eq!(
        (i.urgency.as_str(), i.title.as_str()),
        ("emergency", "Water on the floor")
    );
    // With a dedup key and a severity it goes through the API's path.
    let form = format!("service={sid}&title=Freezer+warm&dedup=freezer&severity=critical");
    let r = h.post(page, &h.member, &form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let n = db::open_alert(&h.state.engine.db, sid, "freezer")
        .await
        .unwrap()
        .unwrap()
        .incident;
    let i = db::incident(&h.state.engine.db, n).await.unwrap().unwrap();
    assert_eq!(i.urgency.as_str(), "emergency");
    assert_eq!(i.source_name.as_deref(), Some("Sam"));
    // The API's own errors come back as sentences.
    let form = format!("service={sid}&title=x&action=resolve");
    let r = h.post(page, &h.member, &form).await;
    assert!(
        r.body.contains("dedup is required to resolve an alert"),
        "{}",
        r.body
    );
    // The preview shows the body as typed.
    let form = format!("service={sid}&title=Hi&urgency=low");
    let r = h.post(&format!("{page}/preview"), &h.member, &form).await;
    assert!(
        r.body.contains("&#34;urgency&#34;: &#34;low&#34;"),
        "{}",
        r.body
    );
    // The old address still leads here.
    let r = h.get(&format!("/services/{sid}/trigger"), &h.member).await;
    assert!(r.location.starts_with("/incidents/new"));
}

#[tokio::test]
async fn admins_make_policies_and_services_use_them() {
    let h = hub().await;
    let (dylan, sam) = ids(&h).await;
    let form = format!(
        "op=save&name=Home&repeat_count=1&layers=2&delay_0=5&people_0={dylan}&delay_1=10&people_1={sam}"
    );
    let r = h.post("/escalation-policies/new", &h.member, &form).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = h.post("/escalation-policies/new", &h.admin, &form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let page = h.get(&r.location, &h.member).await;
    assert!(page.body.contains("Layer 2") && page.body.contains("escalates after 5 minutes"));
    // Sam has no contact methods, so the page warns.
    assert!(page
        .body
        .contains("Sam has no emergency rule that reaches a contact method"));
    // Adding a layer re-shows the form without saving.
    let r = h
        .post(
            "/escalation-policies/new",
            &h.admin,
            "op=add&name=X&layers=1&delay_0=5",
        )
        .await;
    assert!(r.body.contains("Layer 2"));
    let pid = db::policy_by_name(&h.state.engine.db, "Home")
        .await
        .unwrap()
        .unwrap()
        .id;
    let settings = format!(
        "name=Appliances&default_urgency=emergency&policy_id={pid}&trigger_delay_min=4&ack_timeout_min=0&auto_resolve_min=0&group_window_min=10"
    );
    let r = h
        .post(
            &format!("/services/{}/settings", h.service.id),
            &h.admin,
            &settings,
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let s = db::service(&h.state.engine.db, h.service.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((s.policy_id, s.trigger_delay_min), (Some(pid), 4));
}

#[tokio::test]
async fn people_edit_their_own_rules_only() {
    let h = hub().await;
    let (dylan, sam) = ids(&h).await;
    let r = h.get(&format!("/people/{sam}"), &h.member).await;
    assert!(
        r.body.contains("Every desktop · CODE RED takeover"),
        "new people get the defaults"
    );
    let r = h
        .get(&format!("/people/{dylan}/rules/new"), &h.member)
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = h
        .post(
            &format!("/people/{sam}/methods/new"),
            &h.member,
            "kind=push&name=iPhone&address=notify.mobile_app_sams_iphone",
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let m = db::contact_methods(&h.state.engine.db, sam).await.unwrap()[0].id;
    let form = format!("urgency=high&delay=2&target=method:{m}&style_push=time_sensitive&repeats=1&repeat=5&if_home=no");
    let r = h
        .post(&format!("/people/{sam}/rules/new"), &h.member, &form)
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let page = h.get(&format!("/people/{sam}"), &h.member).await;
    assert!(page.body.contains("iPhone · time-sensitive push") && page.body.contains(">away<"));
    // Admins can edit anyone's.
    let r = h.get(&format!("/people/{sam}/rules/new"), &h.admin).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn incidents_can_be_reassigned_snoozed_and_merged() {
    let h = hub().await;
    let (_, sam) = ids(&h).await;
    let a = h.incident("Freezer warm").await;
    let b = h.incident("Freezer door open").await;
    let r = h
        .post(
            &format!("/incidents/{a}/reassign"),
            &h.admin,
            &format!("to=person:{sam}&note=Sam+is+home"),
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let page = h.get(&format!("/incidents/{a}"), &h.member).await;
    assert!(page.body.contains("Reassigned to Sam by Dylan"));
    // Bulk snooze needs a duration, so it shows the sheet first.
    let r = h
        .post(
            "/incidents/bulk",
            &h.admin,
            &format!("action=snooze&n={a}&n={b}"),
        )
        .await;
    assert!(
        r.location.starts_with("/incidents/act/snooze?n="),
        "{}",
        r.location
    );
    let sheet = h.get(&r.location, &h.admin).await;
    assert!(sheet.body.contains("Snooze 2 incidents") && sheet.body.contains("4 hours"));
    h.post(&format!("/incidents/{a}/acknowledge"), &h.admin, "")
        .await;
    let r = h
        .post(
            "/incidents/act/snooze",
            &h.admin,
            &format!("n={a}&minutes=60"),
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let page = h.get(&format!("/incidents/{a}"), &h.member).await;
    assert!(page.body.contains("Snoozed until"));
    let r = h
        .post(
            &format!("/incidents/{a}/merge"),
            &h.admin,
            &format!("with={b}"),
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(h.status(b).await, Status::Resolved);
    let r = h.post(&format!("/incidents/{a}/merge"), &h.admin, "").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn maintenance_from_the_service_page() {
    let h = hub().await;
    let page = format!("/services/{}", h.service.id);
    let r = h
        .post(&format!("{page}/maintenance"), &h.member, "hours=1")
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let r = h.get(&page, &h.member).await;
    assert!(r.body.contains("In maintenance"));
    let ev = Event::trigger("Router down");
    let out = h.state.engine.ingest(&h.service, None, ev).await.unwrap();
    assert_eq!(out.result, Outcome::Suppressed);
    // What was held back is on the window's page, not the service's.
    let r = h.get(&page, &h.member).await;
    assert!(!r.body.contains("Router down"));
    let r = h.get("/maintenance", &h.member).await;
    assert!(r.body.contains("End now") && r.body.contains("1 held back"));
    let (open, _) = db::windows(&h.state.engine.db, h.state.engine.now())
        .await
        .unwrap();
    let w = h
        .get(&format!("/maintenance/{}", open[0].id), &h.member)
        .await;
    assert!(w.body.contains("Held back") && w.body.contains("Router down"));
    h.post(&format!("/maintenance/{}/end", open[0].id), &h.member, "")
        .await;
    let r = h.get(&page, &h.member).await;
    assert!(!r.body.contains("In maintenance"));
}

#[tokio::test]
async fn layers_and_rules_take_presence_conditions() {
    let h = hub().await;
    let (dylan, sam) = ids(&h).await;
    let form = format!(
        "op=save&name=House&repeat_count=0&layers=2&everyone_0=1&delay_0=5&if_home_0=yes&if_awake_0=yes&unknown_0=wait&delay_1=10&people_1={dylan}"
    );
    let r = h.post("/escalation-policies/new", &h.admin, &form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let page = h.get(&r.location, &h.member).await;
    assert!(
        page.body
            .contains("Only if home and awake; if unknown, waits until it&#39;s known"),
        "{}",
        page.body
    );
    let edit = h.get(&format!("{}/edit", r.location), &h.admin).await;
    assert!(edit
        .body
        .contains(r#"name="if_home_0" value="yes" checked"#));
    assert!(edit.body.contains(r#"<option value="wait" selected>"#));
    let layers = db::layers(
        &h.state.engine.db,
        db::policy_by_name(&h.state.engine.db, "House")
            .await
            .unwrap()
            .unwrap()
            .id,
    )
    .await
    .unwrap();
    assert_eq!(layers[1].conditions, vec![], "layer 2 has none");
    // A rule that waits.
    let form =
        "urgency=emergency&delay=0&target=every:push&style_push=critical&if_home=yes&unknown=wait";
    let r = h
        .post(&format!("/people/{sam}/rules/new"), &h.member, form)
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let rules = db::rules(
        &h.state.engine.db,
        sam,
        Some(crate::model::Urgency::Emergency),
    )
    .await
    .unwrap();
    let r = rules.iter().find(|r| r.conditions == "home").unwrap();
    assert_eq!(r.if_unknown(), crate::model::IfUnknown::Wait);
}
