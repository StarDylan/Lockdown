//! People acting on incidents.

use super::*;

#[tokio::test]
async fn people_acknowledge_unacknowledge_and_resolve() {
    let w = world().await;
    let a = w.send(keyed("a", "a")).await.incident.unwrap();
    let b = w.send(keyed("b", "b")).await.incident.unwrap();
    assert_eq!(
        w.engine
            .acknowledge(&[a, b], &w.dylan, "on it")
            .await
            .unwrap(),
        2
    );
    let i = w.incident(a).await;
    assert_eq!(
        (
            i.status(),
            i.acknowledged_by_name.as_deref(),
            i.last_note.as_deref()
        ),
        (Status::Acknowledged, Some("Dylan"), Some("on it"))
    );

    assert_eq!(w.engine.unacknowledge(&[a], &w.dylan, "").await.unwrap(), 1);
    let i = w.incident(a).await;
    assert_eq!((i.status(), i.acknowledged_at), (Status::Triggered, None));

    assert_eq!(w.engine.resolve(&[a, b], &w.dylan, "").await.unwrap(), 2);
    assert_eq!(
        w.engine.resolve(&[a], &w.dylan, "").await.unwrap(),
        0,
        "already resolved"
    );
    let alerts = db::alerts_for(&w.engine.db, a).await.unwrap();
    assert_eq!(alerts[0].status, "resolved");
    // A late resolve from the source changes nothing.
    assert_eq!(
        w.send(action(Action::Resolve, "a")).await.result,
        Outcome::Ignored
    );
}

#[tokio::test]
async fn notes_and_urgency_are_logged() {
    let w = world().await;
    let n = w.send(keyed("a", "a")).await.incident.unwrap();
    w.engine
        .add_note(n, &w.dylan, "plumber booked for 8:00 AM")
        .await
        .unwrap();
    w.engine
        .set_urgency(n, &w.dylan, Urgency::Low)
        .await
        .unwrap();
    let i = w.incident(n).await;
    assert_eq!(i.urgency(), Urgency::Low);
    let kinds: Vec<_> = db::timeline(&w.engine.db, n)
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.kind)
        .collect();
    assert_eq!(kinds, ["urgency", "note", "assigned", "triggered"]);
    assert!(w.engine.add_note(n, &w.dylan, " ").await.is_err());
}

#[tokio::test]
async fn a_manual_incident_keeps_its_title_and_urgency() {
    let w = world().await;
    let m = Manual {
        title: "Smoke in the garage".into(),
        urgency: Urgency::Emergency,
    };
    let n = w.engine.open_manual(&w.service, &w.dylan, m).await.unwrap();
    let i = w.incident(n).await;
    assert_eq!(i.title, "Smoke in the garage");
    assert_eq!(i.urgency(), Urgency::Emergency);
    assert_eq!(i.source_name.as_deref(), Some("manual"));
}

#[tokio::test]
async fn changes_are_announced() {
    let w = world().await;
    let mut rx = w.engine.subscribe();
    let n = w.send(keyed("a", "a")).await.incident.unwrap();
    assert_eq!(rx.recv().await.unwrap(), Change { incident: n });
}

#[tokio::test]
async fn only_a_notes_writer_can_edit_it() {
    let w = world().await;
    let n = w.send(Event::trigger("Leak")).await.incident.unwrap();
    w.engine
        .add_note(n, &w.dylan, "plumber at 9")
        .await
        .unwrap();
    let id = db::timeline(&w.engine.db, n).await.unwrap()[0].id;
    let sam = Actor::Person(w.person("Sam").await);
    assert!(w.engine.edit_note(id, &sam, "nope").await.is_err());
    w.engine
        .edit_note(id, &w.dylan, "plumber at 10")
        .await
        .unwrap();
    let note = db::timeline(&w.engine.db, n).await.unwrap().remove(0);
    assert_eq!(
        (note.text.as_str(), note.edited_at.is_some()),
        ("plumber at 10", true)
    );
    assert_eq!(
        w.incident(n).await.last_note.as_deref(),
        Some("plumber at 10")
    );
}
