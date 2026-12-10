//! The Home Assistant connection on the Integrations page
//! (homeassistant.md, "Setup"): its status, a one-time connection token, and
//! disconnecting. Only admins change it.

use super::auth::Layout;
use super::{render, St, User, WebResult};
use crate::db;
use crate::time::{ago, clock_time, Millis};
use askama::Template;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect, Response};
use serde_json::json;

/// The card at the top of the Integrations page.
pub struct HaCard {
    /// "connected", "offline" or "none".
    pub state: &'static str,
    pub headline: String,
    pub facts: Vec<(&'static str, String)>,
    /// A connection token is waiting to be used, until this time.
    pub token_until: Option<String>,
}

pub async fn card(s: &super::AppState) -> anyhow::Result<HaCard> {
    let link = db::ha_link(&s.engine.db).await?;
    let now = s.engine.now();
    let connected = s.ha.is_connected();
    let (state, headline) = match (connected, link.linked) {
        (true, _) => ("connected", "Connected".to_string()),
        (false, true) => (
            "offline",
            match link.last_seen_at {
                Some(t) => format!("Not connected: last heard from {}", ago(t, now)),
                None => "Set up, but it hasn't connected yet".into(),
            },
        ),
        (false, false) => ("none", "Not set up".into()),
    };
    let mut facts = vec![];
    if let (true, Some(t)) = (connected, link.connected_at) {
        facts.push(("Connected since", crate::time::date_time(t)));
    }
    if link.linked {
        if let Some(v) = link.ha_version.filter(|v| !v.is_empty()) {
            facts.push(("Home Assistant", v));
        }
        if let Some(v) = link.integration_version.filter(|v| !v.is_empty()) {
            facts.push(("Lockdown integration", v));
        }
        let c = &link.catalog;
        facts.push((
            "Found",
            [
                count(c.phones().count(), "phone"),
                count(c.others().count(), "other notify service"),
                count(c.scripts.len(), "script"),
                count(c.entities.len(), "entity for presence"),
            ]
            .join(", "),
        ));
    }
    Ok(HaCard {
        state,
        headline,
        facts,
        token_until: link.setup_until.filter(|t| *t > now).map(clock_time),
    })
}

/// "1 phone", "2 scripts", "3 entities for presence".
fn count(n: usize, one: &str) -> String {
    if n == 1 {
        return format!("1 {one}");
    }
    let many = match one.split_once(' ') {
        Some(("entity", rest)) => format!("entities {rest}"),
        _ => format!("{one}s"),
    };
    format!("{n} {many}")
}

#[derive(Template)]
#[template(path = "ha_connect.html")]
struct ConnectPage {
    l: Layout,
    token: String,
    until: String,
    base: String,
    relink: bool,
}

/// Makes a one-time connection token and shows it with the setup steps.
pub async fn connect(State(s): St, u: User) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    let now: Millis = s.engine.now();
    let relink = db::ha_link(db).await?.linked;
    let token = db::new_setup_token(db, now).await?;
    db::audit(
        db,
        now,
        Some(u.person.id),
        "home_assistant",
        "1",
        &json!({"token": "made"}),
    )
    .await?;
    Ok(render(&ConnectPage {
        l: u.layout("integrations", "Connect Home Assistant"),
        token,
        until: clock_time(now + db::SETUP_VALID),
        base: s.engine.public_url.clone(),
        relink,
    }))
}

pub async fn disconnect(State(s): St, u: User) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    db::unlink_ha(db).await?;
    s.ha.drop_connection();
    let now = s.engine.now();
    db::audit(
        db,
        now,
        Some(u.person.id),
        "home_assistant",
        "1",
        &json!({"disconnected": true}),
    )
    .await?;
    Ok(Redirect::to("/integrations#home-assistant").into_response())
}
