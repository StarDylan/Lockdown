//! Engine scenarios against an in-memory database and a hand-moved clock.

use super::*;
use crate::db::{self, Service, ServiceFields};
use crate::model::{Action, Priority, Severity, Urgency};
use crate::time::{FakeClock, MINUTE};

mod actions;
mod escalation;
mod routing;
mod support;
mod timers;

pub(crate) struct World {
    pub engine: Arc<Engine>,
    pub clock: Arc<FakeClock>,
    pub out: Arc<FakeOutside>,
    pub service: Service,
    pub dylan: Actor,
}

pub(crate) async fn world() -> World {
    world_with(0).await
}

pub(crate) async fn world_with(group_window_min: i64) -> World {
    let pool = db::memory().await.unwrap();
    let clock = Arc::new(FakeClock::new(1_765_000_000_000));
    let out = Arc::new(FakeOutside::default());
    let engine = Engine::new(pool.clone(), clock.clone(), "http://hub.test")
        .with_outside(out.clone(), out.clone());
    let engine = Arc::new(engine);
    let fields = ServiceFields {
        group_window_min,
        ..ServiceFields::named("Appliances")
    };
    let id = db::create_service(&pool, &fields, 0).await.unwrap();
    let service = db::service(&pool, id).await.unwrap().unwrap();
    let dylan = db::sign_in_person(&pool, "sub-dylan", "Dylan", None, true, 0)
        .await
        .unwrap();
    World {
        engine,
        clock,
        out,
        service,
        dylan: Actor::Person(dylan),
    }
}

impl World {
    pub async fn send(&self, ev: Event) -> IngestResult {
        self.engine.ingest(&self.service, None, ev).await.unwrap()
    }
    pub async fn incident(&self, n: i64) -> db::Incident {
        db::incident(&self.engine.db, n).await.unwrap().unwrap()
    }
}

pub(crate) fn keyed(title: &str, dedup: &str) -> Event {
    Event {
        dedup: Some(dedup.into()),
        ..Event::trigger(title)
    }
}

pub(crate) fn action(a: Action, dedup: &str) -> Event {
    Event {
        action: a,
        title: None,
        ..keyed("", dedup)
    }
}

#[tokio::test]
async fn a_trigger_opens_an_incident_with_the_service_default() {
    let w = world().await;
    let r = w.send(Event::trigger("Washer finished")).await;
    assert_eq!(r.result, Outcome::Created);
    assert!(r.dedup.starts_with("auto-"));
    let i = w.incident(r.incident.unwrap()).await;
    assert_eq!(
        (i.status(), i.urgency(), i.priority()),
        (Status::Triggered, Urgency::High, None)
    );
    assert_eq!(i.alert_count, 1);
    let log = db::timeline(&w.engine.db, i.number).await.unwrap();
    let last = log.last().unwrap();
    assert_eq!(last.kind, "triggered");
    assert_eq!(
        log[0].text,
        "Nobody assigned: the service has no escalation policy"
    );
    assert_eq!(
        last.detail.as_deref(),
        Some("The service's default urgency: high.")
    );
}

#[tokio::test]
async fn severity_maps_to_urgency_and_priority_unless_the_event_says() {
    let w = world().await;
    let ev = Event {
        severity: Some(Severity::Warning),
        ..Event::trigger("Disk 85%")
    };
    let r = w.send(ev).await;
    assert_eq!(
        (r.urgency, r.priority),
        (Some(Urgency::Low), Some(Priority(4)))
    );
    let ev = Event {
        severity: Some(Severity::Warning),
        urgency: Some(Urgency::High),
        ..Event::trigger("x")
    };
    let r = w.send(ev).await;
    assert_eq!(
        (r.urgency, r.priority),
        (Some(Urgency::High), Some(Priority(4)))
    );
}

#[tokio::test]
async fn the_same_dedup_key_updates_the_alert() {
    let w = world().await;
    let a = w.send(keyed("Freezer 2 °F", "freezer")).await;
    let b = w.send(keyed("Freezer 5 °F", "freezer")).await;
    assert_eq!(b.result, Outcome::Updated);
    assert_eq!((a.incident, a.alert), (b.incident, b.alert));
    let alerts = db::alerts_for(&w.engine.db, a.incident.unwrap())
        .await
        .unwrap();
    assert_eq!(
        (
            alerts.len(),
            alerts[0].event_count,
            alerts[0].title.as_str()
        ),
        (1, 2, "Freezer 5 °F")
    );
}

#[tokio::test]
async fn resolving_every_alert_resolves_the_incident() {
    let w = world_with(10).await;
    let a = w.send(keyed("Freezer warm", "temp")).await;
    w.clock.advance(3 * MINUTE);
    let b = w.send(keyed("Freezer door open", "door")).await;
    assert_eq!(b.result, Outcome::Grouped);
    assert_eq!(a.incident, b.incident);
    let n = a.incident.unwrap();

    let r = w.send(action(Action::Resolve, "door")).await;
    assert_eq!(r.result, Outcome::Resolved);
    assert_eq!(w.incident(n).await.status(), Status::Triggered);
    w.send(action(Action::Resolve, "temp")).await;
    let i = w.incident(n).await;
    assert_eq!(i.status(), Status::Resolved);
    assert!(i.resolved_at.is_some());

    // The key can fire again: a new alert and a new incident.
    let again = w.send(keyed("Freezer warm", "temp")).await;
    assert_eq!(again.result, Outcome::Created);
    assert_ne!(again.incident, a.incident);
}

#[tokio::test]
async fn grouping_stops_at_the_window_and_raises_urgency() {
    let w = world_with(10).await;
    let low = Event {
        urgency: Some(Urgency::Low),
        priority: Some(Priority(4)),
        ..keyed("a", "a")
    };
    let a = w.send(low).await;
    w.clock.advance(5 * MINUTE);
    let high = Event {
        severity: Some(Severity::Critical),
        ..keyed("b", "b")
    };
    w.send(high).await;
    let i = w.incident(a.incident.unwrap()).await;
    assert_eq!(
        (i.urgency(), i.priority(), i.alert_count),
        (Urgency::High, Some(Priority(2)), 2)
    );
    w.clock.advance(6 * MINUTE);
    let c = w.send(keyed("c", "c")).await;
    assert_eq!(c.result, Outcome::Created);
}

#[tokio::test]
async fn without_a_window_alerts_never_group() {
    let w = world().await;
    let a = w.send(keyed("a", "a")).await;
    let b = w.send(keyed("b", "b")).await;
    assert_ne!(a.incident, b.incident);
}

#[tokio::test]
async fn sources_acknowledge_and_unknown_keys_are_ignored() {
    let w = world().await;
    let a = w.send(keyed("a", "a")).await;
    let r = w.send(action(Action::Acknowledge, "a")).await;
    assert_eq!(r.result, Outcome::Acknowledged);
    assert_eq!(
        w.incident(a.incident.unwrap()).await.status(),
        Status::Acknowledged
    );
    let again = w.send(action(Action::Acknowledge, "a")).await;
    assert_eq!(again.result, Outcome::Ignored);
    let none = w.send(action(Action::Resolve, "nope")).await;
    assert_eq!((none.result, none.incident), (Outcome::Ignored, None));
}

#[tokio::test]
async fn events_without_what_they_need_are_invalid() {
    let w = world().await;
    let e = w
        .engine
        .ingest(&w.service, None, Event::trigger("  "))
        .await
        .unwrap_err();
    assert!(matches!(e, IngestError::Invalid(m) if m == "title is required to trigger an alert"));
    let ev = Event {
        dedup: None,
        ..action(Action::Resolve, "")
    };
    let e = w.engine.ingest(&w.service, None, ev).await.unwrap_err();
    assert!(matches!(e, IngestError::Invalid(m) if m == "dedup is required to resolve an alert"));
}
