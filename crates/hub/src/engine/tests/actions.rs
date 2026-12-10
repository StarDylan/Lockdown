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
async fn notes_urgency_and_priority_are_logged() {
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
    w.engine
        .set_priority(n, &w.dylan, Some(Priority(1)))
        .await
        .unwrap();
    let i = w.incident(n).await;
    assert_eq!(
        (i.urgency(), i.priority()),
        (Urgency::Low, Some(Priority(1)))
    );
    let kinds: Vec<_> = db::timeline(&w.engine.db, n)
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.kind)
        .collect();
    assert_eq!(
        kinds,
        ["priority", "urgency", "note", "assigned", "triggered"]
    );
    assert!(w.engine.add_note(n, &w.dylan, " ").await.is_err());
}

#[tokio::test]
async fn drills_are_labelled() {
    let w = world().await;
    let m = Manual {
        title: "Smoke in the garage".into(),
        urgency: Urgency::High,
        priority: Some(Priority(1)),
        drill: true,
    };
    let n = w.engine.open_manual(&w.service, &w.dylan, m).await.unwrap();
    let i = w.incident(n).await;
    assert!(i.is_drill);
    assert_eq!(i.title, "DRILL: Smoke in the garage");
    assert_eq!(i.source_name.as_deref(), Some("drill"));
}

#[tokio::test]
async fn changes_are_announced() {
    let w = world().await;
    let mut rx = w.engine.subscribe();
    let n = w.send(keyed("a", "a")).await.incident.unwrap();
    assert_eq!(rx.recv().await.unwrap(), Change { incident: n });
}
