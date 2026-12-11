//! Deleting incidents, services, people and notes as if they never existed
//! (V55).

use super::support::L;
use super::*;
use crate::db::WindowFields;
use crate::model::MethodKind;

async fn rows(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&w.engine.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn only_resolved_incidents_are_deleted_and_numbers_stay_used() {
    let w = world().await;
    let a = w.send(keyed("a", "a")).await.incident.unwrap();
    let b = w.send(keyed("b", "b")).await.incident.unwrap();
    w.engine.add_note(b, &w.dylan, "looking").await.unwrap();

    let e = w.engine.delete_incidents(&[a, b]).await.unwrap_err();
    assert_eq!(e.to_string(), format!("resolve #{a}, #{b} first"));
    assert_eq!(rows(&w, "SELECT COUNT(*) FROM incidents").await, 2);

    w.engine.resolve(&[a, b], &w.dylan, "").await.unwrap();
    assert_eq!(w.engine.delete_incidents(&[b, b, 999]).await.unwrap(), 1);
    assert!(db::incident(&w.engine.db, b).await.unwrap().is_none());
    for table in [
        "alerts",
        "log_entries",
        "deliveries",
        "jobs",
        "incident_assignees",
    ] {
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE incident = {b}");
        assert_eq!(rows(&w, &sql).await, 0, "{table}");
    }
    assert!(rows(&w, "SELECT COUNT(*) FROM alerts").await > 0, "a stays");

    // The newest number was deleted, and still isn't handed out again.
    let c = w.send(keyed("c", "c")).await.incident.unwrap();
    assert_eq!(c, b + 1);
}

#[tokio::test]
async fn deleting_a_service_takes_its_history_and_only_its_windows() {
    let mut w = world().await;
    let sam = w.person("Sam").await;
    w.policy("Everyone", vec![L(5, false, vec![sam.id])], 0)
        .await;
    let db = w.engine.db.clone();
    let other = db::create_service(&db, &db::ServiceFields::named("Homelab"), 0)
        .await
        .unwrap();
    db::create_integration(&db, w.service.id, "Grafana", "grafana", 0)
        .await
        .unwrap();
    let window = |services: Vec<i64>| WindowFields {
        start: 0,
        end: 1,
        services,
        ..WindowFields::default()
    };
    db::create_window(&db, &window(vec![w.service.id]), None, 0)
        .await
        .unwrap();
    let shared = db::create_window(&db, &window(vec![w.service.id, other]), None, 0)
        .await
        .unwrap();
    let n = w
        .send(keyed("Freezer warm", "temp"))
        .await
        .incident
        .unwrap();

    let e = w.engine.delete_service(w.service.id).await.unwrap_err();
    assert_eq!(e.to_string(), format!("resolve #{n} first"));

    w.engine.resolve(&[n], &w.dylan, "").await.unwrap();
    w.engine.delete_service(w.service.id).await.unwrap();
    assert!(db::service(&db, w.service.id).await.unwrap().is_none());
    for table in [
        "incidents",
        "alerts",
        "log_entries",
        "deliveries",
        "integrations",
    ] {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        assert_eq!(rows(&w, &sql).await, 0, "{table}");
    }
    assert_eq!(
        rows(&w, "SELECT COUNT(*) FROM maintenance_windows").await,
        1
    );
    assert_eq!(db::window_services(&db, shared).await.unwrap(), vec![other]);
    // The policy and the people aren't the service's.
    assert_eq!(rows(&w, "SELECT COUNT(*) FROM layer_targets").await, 1);
}

#[tokio::test]
async fn deleting_a_person_keeps_the_history_they_were_part_of() {
    let mut w = world().await;
    let sam = w.person("Sam").await;
    let phone = w.method(sam.id, MethodKind::Push, "iPhone").await;
    w.rule(sam.id, Urgency::Emergency, 0, phone, "critical", 0, "")
        .await;
    w.policy("Sam", vec![L(5, false, vec![sam.id])], 0).await;
    let db = w.engine.db.clone();
    db::create_api_token(&db, sam.id, "shortcut", 0)
        .await
        .unwrap();
    let (device, _) = db::pair_device(&db, sam.id, "Mac", None, 0).await.unwrap();
    let n = w.send(keyed("Smoke", "smoke")).await.incident.unwrap();
    w.tick(0).await;
    assert_eq!(w.sent(), ["iPhone"]);
    let as_sam = Actor::Person(sam.clone());
    w.engine.add_note(n, &as_sam, "it's toast").await.unwrap();
    w.engine.acknowledge(&[n], &as_sam, "").await.unwrap();

    let computers = w.engine.delete_person(sam.id).await.unwrap();
    assert_eq!(computers, [device]);
    for table in [
        "contact_methods",
        "notification_rules",
        "api_tokens",
        "devices",
        "layer_targets",
        "incident_assignees",
        "deliveries",
    ] {
        let sql = format!("SELECT COUNT(*) FROM {table} WHERE person_id = {}", sam.id);
        assert_eq!(rows(&w, &sql).await, 0, "{table}");
    }
    let sql = format!("SELECT COUNT(*) FROM people WHERE id = {}", sam.id);
    assert_eq!(rows(&w, &sql).await, 0);
    // The incident still says what happened, and keeps Sam's note.
    let story = w.story(n).await;
    assert!(
        story.contains(&"Acknowledged by Sam".to_string()),
        "{story:?}"
    );
    assert!(story.contains(&"it's toast".to_string()), "{story:?}");
    let i = w.incident(n).await;
    assert_eq!(i.last_note.as_deref(), Some("it's toast"));
    assert_eq!(i.acknowledged_by_name, None);
    assert!(w.engine.delete_person(sam.id).await.is_err());
}

#[tokio::test]
async fn only_the_writer_deletes_a_note_and_the_list_follows() {
    let w = world().await;
    let sam = Actor::Person(w.person("Sam").await);
    let n = w.send(keyed("a", "a")).await.incident.unwrap();
    w.engine.add_note(n, &w.dylan, "first").await.unwrap();
    w.engine.add_note(n, &w.dylan, "second").await.unwrap();
    let id: i64 = sqlx::query_scalar("SELECT id FROM log_entries WHERE text = 'second'")
        .fetch_one(&w.engine.db)
        .await
        .unwrap();
    let e = w.engine.delete_note(id, &sam).await.unwrap_err();
    assert_eq!(
        e.to_string(),
        "only the person who wrote a note can delete it"
    );
    assert_eq!(w.engine.delete_note(id, &w.dylan).await.unwrap(), n);
    assert_eq!(w.incident(n).await.last_note.as_deref(), Some("first"));
    assert!(!w.story(n).await.contains(&"second".to_string()));
}
