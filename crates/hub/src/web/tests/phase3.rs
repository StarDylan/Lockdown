//! Phase 3's pages: connecting Home Assistant, contact methods picked from
//! what it found, and presence.

use super::*;
use crate::db::{Catalog, CatalogItem};
use crate::model::Signal;

fn item(id: &str, name: &str, mobile: bool) -> CatalogItem {
    CatalogItem {
        id: id.into(),
        name: name.into(),
        mobile,
    }
}

#[tokio::test]
async fn admins_connect_and_disconnect_home_assistant() {
    let h = hub().await;
    let r = h.get("/integrations", &h.member).await;
    assert!(r.body.contains("Not set up") && !r.body.contains("Connect Home Assistant</button>"));
    let r = h
        .post("/integrations/home-assistant/connect", &h.member, "")
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let r = h.get("/integrations", &h.admin).await;
    assert!(r.body.contains("Connect Home Assistant</button>"));
    let r = h
        .post("/integrations/home-assistant/connect", &h.admin, "")
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("value=\"ldha_setup_"), "{}", r.body);
    assert!(r.body.contains("http://hub.test"));
    let r = h.get("/integrations", &h.admin).await;
    assert!(r.body.contains("A connection token is waiting to be used"));

    let db = &h.state.engine.db;
    let setup = db::new_setup_token(db, h.state.engine.now()).await.unwrap();
    db::redeem_setup_token(db, &setup, h.state.engine.now())
        .await
        .unwrap();
    db::ha_hello(db, h.state.engine.now(), "2026.2.3", "0.3.0")
        .await
        .unwrap();
    let r = h.get("/integrations", &h.admin).await;
    assert!(
        r.body.contains("Not connected: last heard from"),
        "{}",
        r.body
    );
    assert!(r.body.contains("2026.2.3"));
    let _rx = h.state.ha.attach();
    let r = h.get("/integrations", &h.admin).await;
    assert!(r.body.contains(">Connected<"));

    let r = h
        .post("/integrations/home-assistant/disconnect", &h.admin, "")
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert!(!h.state.ha.is_connected());
    assert!(!db::ha_link(db).await.unwrap().linked);
}

#[tokio::test]
async fn contact_methods_are_picked_from_what_home_assistant_found() {
    let h = hub().await;
    let db = &h.state.engine.db;
    let r = h.get("/people/1/methods/new", &h.admin).await;
    assert!(r.body.contains("type them in") && !r.body.contains("From Home Assistant"));
    let catalog = Catalog {
        notify: vec![
            item("notify.mobile_app_dylans_iphone", "Dylan's iPhone", true),
            item("notify.living_room_tv", "Living room TV", false),
        ],
        scripts: vec![item(
            "script.flash_kitchen_red",
            "Flash kitchen lights red",
            false,
        )],
        entities: vec![item("person.dylan", "Dylan", false)],
    };
    db::save_catalog(db, &catalog).await.unwrap();
    let r = h.get("/people/1/methods/new", &h.admin).await;
    assert!(r.body.contains("From Home Assistant"));
    assert!(r
        .body
        .contains("value=\"push|notify.mobile_app_dylans_iphone\""));
    assert!(r.body.contains("value=\"script|script.flash_kitchen_red\""));

    let form = "pick=push%7Cnotify.mobile_app_dylans_iphone&pick_name=";
    let r = h.post("/people/1/methods/new", &h.admin, form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{}", r.body);
    let form = "pick=script%7Cscript.flash_kitchen_red&pick_name=Kitchen+lights";
    h.post("/people/1/methods/new", &h.admin, form).await;
    let methods = db::contact_methods(db, 1).await.unwrap();
    let got: Vec<(&str, &str, &str)> = methods
        .iter()
        .map(|m| (m.kind.as_str(), m.name.as_str(), m.address.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("push", "Dylan's iPhone", "notify.mobile_app_dylans_iphone"),
            ("script", "Kitchen lights", "script.flash_kitchen_red"),
        ]
    );
}

#[tokio::test]
async fn presence_is_set_on_each_persons_page() {
    let h = hub().await;
    let db = &h.state.engine.db;
    let r = h.get("/people/1?tab=presence", &h.member).await;
    assert!(r
        .body
        .contains("Home Assistant isn't connected, so every signal is unknown"));
    let form = "entity_home=person.dylan&yes_home=&entity_awake=input_boolean.dylan_awake&yes_awake=on&entity_in_meeting=&yes_in_meeting=";
    let r = h.post("/people/1/presence", &h.member, form).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "Sam can't change Dylan's");
    let r = h.post("/people/1/presence", &h.admin, form).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    let home = db::presence_source(db, 1, Signal::Home)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (home.entity_id.as_str(), home.yes_states.as_str()),
        ("person.dylan", "home")
    );
    assert!(db::presence_source(db, 1, Signal::InMeeting)
        .await
        .unwrap()
        .is_none());

    let r = h.get("/people/1", &h.member).await;
    assert!(
        r.body
            .contains("Unknown: Home Assistant isn&#39;t connected (person.dylan)"),
        "{}",
        r.body
    );
    assert!(r.body.contains("From the desktop agents (phase 4)"));
}
