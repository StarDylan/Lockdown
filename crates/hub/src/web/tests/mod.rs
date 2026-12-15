//! Pages and sign-in, driven through the router with a fake clock.

use super::*;
use crate::db;
use crate::engine::{Event, Outcome};
use crate::model::Status;
use crate::time::FakeClock;
use axum::body::Body;
use axum::http::Request;
use tower::ServiceExt;

mod deleting;
mod fixes;
mod health;
mod phase2;
mod phase3;
mod phase5;
mod setup;

/// A hub with one service, an admin (Dylan) and a member (Sam).
pub(crate) struct Hub {
    pub state: Arc<AppState>,
    pub clock: Arc<FakeClock>,
    pub service: db::Service,
    pub admin: String,
    pub member: String,
}

pub(crate) async fn hub() -> Hub {
    let pool = db::memory().await.unwrap();
    let clock = Arc::new(FakeClock::new(1_765_000_000_000));
    let ha = Arc::new(crate::ha::HaHub::new(pool.clone()));
    let agents = Arc::new(crate::agents::AgentHub::new(pool.clone()));
    let outside = Arc::new(crate::outside::Outside {
        ha: ha.clone(),
        ha_presence: ha.clone(),
        agents: agents.clone(),
    });
    let engine = Arc::new(
        Engine::new(pool.clone(), clock.clone(), "http://hub.test")
            .with_outside(outside.clone(), outside),
    );
    let fields = db::ServiceFields {
        description: "Fridge and freezer".into(),
        ..db::ServiceFields::named("Appliances")
    };
    let id = db::create_service(&pool, &fields, 0).await.unwrap();
    let service = db::service(&pool, id).await.unwrap().unwrap();
    let mut tokens = vec![];
    for (sub, name, admin) in [("s-dylan", "Dylan", true), ("s-sam", "Sam", false)] {
        let p = db::sign_in_person(&pool, sub, name, None, admin, 0)
            .await
            .unwrap();
        tokens.push(db::create_session(&pool, p.id, 0, i64::MAX).await.unwrap());
    }
    let state = Arc::new(AppState {
        engine,
        ha,
        agents,
        oidc: None,
        logins: Default::default(),
        health: Default::default(),
    });
    Hub {
        state,
        clock,
        service,
        member: tokens.pop().unwrap(),
        admin: tokens.pop().unwrap(),
    }
}

pub(crate) struct Reply {
    pub status: StatusCode,
    pub location: String,
    pub body: String,
}

impl Hub {
    pub async fn send(&self, req: Request<Body>) -> Reply {
        let r = router(self.state.clone()).oneshot(req).await.unwrap();
        let status = r.status();
        let location = r
            .headers()
            .get(header::LOCATION)
            .or_else(|| r.headers().get("hx-redirect"))
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default();
        let bytes = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        Reply {
            status,
            location,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }
    pub async fn get(&self, path: &str, token: &str) -> Reply {
        let req = Request::get(path).header(header::COOKIE, format!("lockdown_session={token}"));
        self.send(req.body(Body::empty()).unwrap()).await
    }
    pub async fn post(&self, path: &str, token: &str, form: &str) -> Reply {
        let req = Request::post(path)
            .header(header::COOKIE, format!("lockdown_session={token}"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        self.send(req.body(Body::from(form.to_string())).unwrap())
            .await
    }
    pub async fn incident(&self, title: &str) -> i64 {
        let r = self
            .state
            .engine
            .ingest(&self.service, None, Event::trigger(title))
            .await
            .unwrap();
        assert_eq!(r.result, Outcome::Created);
        r.incident.unwrap()
    }
    pub async fn status(&self, n: i64) -> Status {
        db::incident(&self.state.engine.db, n)
            .await
            .unwrap()
            .unwrap()
            .status()
    }
}

#[tokio::test]
async fn pages_need_a_session() {
    let h = hub().await;
    let r = h.get("/incidents?status=any", "nope").await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    assert_eq!(r.location, "/sign-in?next=%2Fincidents%3Fstatus%3Dany");
    let r = h.get("/sign-in", "").await;
    assert!(r.body.contains("Sign-in isn't set up"), "{}", r.body);
}

#[tokio::test]
async fn the_incidents_page_lists_incidents() {
    let h = hub().await;
    let n = h.incident("Freezer above -10 °F").await;
    let r = h.get("/incidents", &h.member).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("Freezer above -10 °F"));
    assert!(r.body.contains(&format!("/incidents/{n}")));
    assert!(
        r.body.contains("(1) Incidents · Lockdown"),
        "the tab title counts triggered incidents"
    );
    let part = h.get("/incidents?partial=1", &h.member).await;
    assert!(part.body.starts_with("<form") && !part.body.contains("<nav"));
    let none = h.get("/incidents?status=resolved", &h.member).await;
    assert!(none.body.contains("No incidents match these filters."));
}

#[tokio::test]
async fn the_incident_page_shows_alerts_and_timeline() {
    let h = hub().await;
    let n = h.incident("Water leak under the sink").await;
    let r = h.get(&format!("/incidents/{n}"), &h.member).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.body.contains("Water leak under the sink"));
    assert!(r.body.contains("Triggered by API on Appliances"));
    assert!(r.body.contains("✓ Acknowledge"));
    let part = h
        .get(&format!("/incidents/{n}?partial=timeline"), &h.member)
        .await;
    assert!(part.body.contains("id=\"timeline\"") && !part.body.contains("<nav"));
    assert_eq!(
        h.get("/incidents/999", &h.member).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn people_act_on_incidents() {
    let h = hub().await;
    let n = h.incident("Door unlocked").await;
    let r = h
        .post(
            &format!("/incidents/{n}/acknowledge"),
            &h.member,
            "note=on+my+way",
        )
        .await;
    assert_eq!(
        (r.status, r.location.as_str()),
        (StatusCode::SEE_OTHER, format!("/incidents/{n}").as_str())
    );
    assert_eq!(h.status(n).await, Status::Acknowledged);
    let page = h.get(&format!("/incidents/{n}"), &h.member).await;
    assert!(page.body.contains("Acknowledged by Sam") && page.body.contains("on my way"));

    h.post(&format!("/incidents/{n}/unacknowledge"), &h.member, "")
        .await;
    assert_eq!(h.status(n).await, Status::Triggered);
    h.post(&format!("/incidents/{n}/note"), &h.member, "text=checking")
        .await;
    h.post(&format!("/incidents/{n}/urgency"), &h.member, "value=low")
        .await;
    let i = db::incident(&h.state.engine.db, n).await.unwrap().unwrap();
    assert_eq!(
        (i.urgency.as_str(), i.last_note.as_deref()),
        ("low", Some("checking"))
    );
    let sheet = h.get(&format!("/incidents/{n}/resolve"), &h.member).await;
    assert!(sheet.body.contains("Resolve #"));
}

#[tokio::test]
async fn bulk_actions_apply_to_ticked_rows() {
    let h = hub().await;
    let (a, b, c) = (
        h.incident("a").await,
        h.incident("b").await,
        h.incident("c").await,
    );
    let r = h
        .post(
            "/incidents/bulk",
            &h.member,
            &format!("action=resolve&n={a}&n={b}&back=%2Fincidents%3Fstatus%3Dany"),
        )
        .await;
    assert_eq!(r.location, "/incidents?status=any");
    assert_eq!(
        (h.status(a).await, h.status(b).await, h.status(c).await),
        (Status::Resolved, Status::Resolved, Status::Triggered)
    );
    let bad = h
        .post(
            "/incidents/bulk",
            &h.member,
            &format!("action=explode&n={c}"),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn posts_from_other_sites_are_refused() {
    let h = hub().await;
    let n = h.incident("x").await;
    let req = Request::post(format!("/incidents/{n}/resolve"))
        .header(header::COOKIE, format!("lockdown_session={}", h.member))
        .header(header::ORIGIN, "https://evil.example")
        .header(header::HOST, "hub.test")
        .body(Body::empty())
        .unwrap();
    assert_eq!(h.send(req).await.status, StatusCode::FORBIDDEN);
    assert_eq!(h.status(n).await, Status::Triggered);
}
