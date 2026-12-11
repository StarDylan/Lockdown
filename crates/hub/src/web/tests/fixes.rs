//! Pages from the round of fixes: Everything windows, editable notes and
//! windows, inline rules, the service's incidents, integrations and the
//! profile's policies.

use super::*;

async fn ids(h: &Hub) -> (i64, i64) {
    let people = db::people(&h.state.engine.db).await.unwrap();
    let id = |n: &str| people.iter().find(|p| p.name == n).unwrap().id;
    (id("Dylan"), id("Sam"))
}

#[tokio::test]
async fn a_window_can_cover_everything_and_be_edited() {
    let h = hub().await;
    let page = h.get("/maintenance/new", &h.member).await;
    assert!(page.body.contains("data-all-or-some") && page.body.contains("Everything"));
    let r = h
        .post("/maintenance/new", &h.member, "starts=now&length=2&unit=h")
        .await;
    assert!(r
        .body
        .contains("Pick the services it covers, or Everything."));
    let form = "service=all&starts=now&length=2&unit=h&description=Router+swap";
    let r = h.post("/maintenance/new", &h.member, form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let list = h.get("/maintenance", &h.member).await;
    assert!(list.body.contains("Router swap") && list.body.contains("<b>Everything</b>"));
    assert!(list.body.contains("Ends in 2 h") && list.body.contains("Lasts 2 h"));
    let out = h
        .state
        .engine
        .ingest(&h.service, None, Event::trigger("Router down"))
        .await
        .unwrap();
    assert_eq!(out.result, Outcome::Suppressed);
    // Editing it: now it covers one service, for 30 minutes.
    let now = h.state.engine.now();
    let (open, _) = db::windows(&h.state.engine.db, now).await.unwrap();
    let id = open[0].id;
    let sid = h.service.id;
    let form = format!("service={sid}&length=30&unit=min&description=Router+swap");
    let r = h
        .post(&format!("/maintenance/{id}"), &h.member, &form)
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let w = db::window(&h.state.engine.db, id).await.unwrap().unwrap();
    assert!(!w.all_services);
    assert_eq!(w.end_at - w.start_at, 30 * 60_000);
    let page = h.get(&format!("/maintenance/{id}"), &h.member).await;
    assert!(page.body.contains("Router down"), "held back, per window");
}

#[tokio::test]
async fn only_a_notes_writer_sees_edit_and_can_save() {
    let h = hub().await;
    let n = h.incident("Leak").await;
    h.post(&format!("/incidents/{n}/note"), &h.member, "text=on+my+way")
        .await;
    let id = db::timeline(&h.state.engine.db, n).await.unwrap()[0].id;
    let mine = h.get(&format!("/incidents/{n}"), &h.member).await;
    assert!(mine.body.contains(&format!("?edit={id}")));
    let theirs = h.get(&format!("/incidents/{n}"), &h.admin).await;
    assert!(!theirs.body.contains(&format!("?edit={id}")));
    let r = h
        .post(&format!("/incidents/notes/{id}"), &h.admin, "text=hijack")
        .await;
    assert!(r.status.is_client_error());
    let r = h
        .post(
            &format!("/incidents/notes/{id}"),
            &h.member,
            "text=here+in+5",
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let page = h.get(&format!("/incidents/{n}"), &h.member).await;
    assert!(page.body.contains("here in 5") && page.body.contains("edited"));
}

#[tokio::test]
async fn rules_edit_in_place_on_the_profile() {
    let h = hub().await;
    let (_, sam) = ids(&h).await;
    let rules = db::rules(&h.state.engine.db, sam, None).await.unwrap();
    let r = &rules[0];
    let inline = h
        .get(&format!("/people/{sam}/rules/{}?inline=1", r.id), &h.member)
        .await;
    assert!(
        inline.body.starts_with("<li class=\"rule-edit\""),
        "{}",
        inline.body
    );
    assert!(!inline.body.contains("<html"));
    let page = h.get(&format!("/people/{sam}"), &h.member).await;
    for level in ["Emergency", "Urgent", "Can wait"] {
        assert!(page.body.contains(level), "{level}");
    }
}

#[tokio::test]
async fn a_service_lists_its_own_incidents() {
    let h = hub().await;
    let n = h.incident("Freezer warm").await;
    let page = h
        .get(&format!("/services/{}/incidents", h.service.id), &h.member)
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(&format!("/incidents/{n}")) && page.body.contains("class=\"irow"));
    let list = h.get("/services", &h.member).await;
    assert!(list.body.contains("1 triggered"));
}

#[tokio::test]
async fn a_second_grafana_points_to_the_first() {
    let h = hub().await;
    let sid = h.service.id;
    let page = format!("/services/{sid}/integrations/new");
    assert!(!h.get(&page, &h.admin).await.body.contains("already sends"));
    h.post(
        &format!("/services/{sid}/integrations"),
        &h.admin,
        "kind=grafana&name=",
    )
    .await;
    let again = h.get(&page, &h.admin).await;
    assert!(
        again.body.contains("already sends") && again.body.contains("Make a separate key anyway")
    );
    // The top-level page is for the hub's connections, not every key.
    let top = h.get("/integrations", &h.admin).await;
    assert!(top.body.contains("Home Assistant") && top.body.contains("1 key"));
}

#[tokio::test]
async fn admins_add_people_to_policies_from_the_profile() {
    let h = hub().await;
    let (dylan, sam) = ids(&h).await;
    let f = db::PolicyFields {
        name: "Home".into(),
        description: String::new(),
        repeat_count: 0,
        layers: vec![db::LayerFields {
            delay_min: 5,
            everyone: false,
            people: vec![dylan],
            conditions: vec![],
            if_unknown: Default::default(),
        }],
    };
    let pid = db::create_policy(&h.state.engine.db, &f, 0).await.unwrap();
    let form = format!("policy={pid}&layer=1");
    let r = h
        .post(&format!("/people/{sam}/policies"), &h.member, &form)
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = h
        .post(&format!("/people/{sam}/policies"), &h.admin, &form)
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let bad = format!("policy={pid}&layer=4");
    let r = h
        .post(&format!("/people/{sam}/policies"), &h.admin, &bad)
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let profile = h.get(&format!("/people/{sam}"), &h.member).await;
    assert!(profile.body.contains("/escalation-policies/") && profile.body.contains("layer 1"));
    // Everyone's avatar opens a menu with their own profile.
    assert!(
        profile.body.contains("My profile")
            && profile.body.contains(&format!("/people/{sam}/tokens"))
    );
    h.post(
        &format!("/people/{sam}/policies/{pid}/remove"),
        &h.admin,
        "",
    )
    .await;
    let profile = h.get(&format!("/people/{sam}"), &h.member).await;
    assert!(profile.body.contains("Not on any policy"));
}

#[tokio::test]
async fn long_dedup_keys_show_eight_characters_and_copy_in_full() {
    let h = hub().await;
    let key = "47ad164d0adac24c37b737477c4e19913e352616f9f2efa8b943e10a27a43164";
    let mut e = Event::trigger("Grafana test");
    e.dedup = Some(key.into());
    let n = h.state.engine.ingest(&h.service, None, e).await.unwrap();
    let r = h
        .get(&format!("/incidents/{}", n.incident.unwrap()), &h.member)
        .await;
    assert_eq!(r.body.matches("<code>47ad164d...</code>").count(), 2);
    assert_eq!(
        r.body
            .matches(&format!(r#"data-copy-text="{key}""#))
            .count(),
        2
    );
    assert!(!r.body.contains(&format!(">{key}<")), "{}", r.body);
}
