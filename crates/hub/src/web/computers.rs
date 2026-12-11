//! Pairing computers (D47, clients.md "Pairing"). The agent opens
//! `/devices/link` in the browser; the signed-in person confirms, and the
//! browser takes a one-time code back to the agent. People › (person) ›
//! Pair a computer explains how to start, and lists their computers.

use super::auth::Layout;
use super::people::load;
use super::{bad_request, render, AppState, St, User, WebResult};
use crate::agents::{callback_url, LinkCode};
use crate::db::{self, Device, Person};
use crate::time::date_time;
use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use lockdown_protocol::LINK_PATH;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route(LINK_PATH, get(link_form).post(link))
        .route("/people/{id}/pair", get(pair_page))
}

#[derive(Deserialize)]
pub struct LinkQuery {
    #[serde(default)]
    name: String,
    #[serde(default)]
    os: String,
    #[serde(default)]
    port: u16,
    #[serde(default)]
    state: String,
    #[serde(default)]
    challenge: String,
    /// Admins can pair a computer for someone else.
    #[serde(default)]
    person: Option<i64>,
}

impl LinkQuery {
    fn is_from_agent(&self) -> bool {
        self.port != 0 && self.challenge.len() >= 43 && !self.state.is_empty()
    }
}

#[derive(Template)]
#[template(path = "device_link.html")]
struct LinkPage {
    l: Layout,
    q: LinkQuery,
    os_name: &'static str,
    people: Vec<Person>,
    me: i64,
}

const NOT_FROM_AGENT: &str =
    "This link didn't come from a Lockdown agent. Press Sign in in the agent's settings again.";

async fn link_form(State(s): St, u: User, Query(mut q): Query<LinkQuery>) -> WebResult<Response> {
    if !q.is_from_agent() {
        return Err(bad_request(NOT_FROM_AGENT));
    }
    let os_name = db::os_name(&q.os);
    if q.name.trim().is_empty() {
        q.name = format!("{}'s {os_name}", u.person.name);
    }
    let people = match u.person.is_admin {
        true => db::people(&s.engine.db).await?,
        false => vec![],
    };
    Ok(render(&LinkPage {
        l: u.layout("people", "Pair this computer"),
        os_name,
        people,
        me: u.person.id,
        q,
    }))
}

async fn link(
    State(s): St,
    u: User,
    headers: HeaderMap,
    Form(q): Form<LinkQuery>,
) -> WebResult<Response> {
    if !q.is_from_agent() {
        return Err(bad_request(NOT_FROM_AGENT));
    }
    let name: String = q.name.trim().chars().take(60).collect();
    if name.is_empty() {
        return Err(bad_request("Give the computer a name."));
    }
    let person = match q.person {
        Some(p) if p != u.person.id => {
            u.require_admin()?;
            load(&s, &u, p, true).await?.id
        }
        _ => u.person.id,
    };
    let code = s.agents.new_code(LinkCode {
        person,
        name,
        os: Some(q.os.clone()).filter(|o| !o.is_empty()),
        challenge: q.challenge.clone(),
        at: s.engine.now(),
    });
    let back = callback_url(q.port, &code, &q.state);
    // htmx would follow a redirect itself, with its own headers, and the
    // agent's one-page server refuses that cross-site request: tell it to
    // send the browser there instead. (The form also opts out of htmx.)
    if headers.contains_key("hx-request") {
        return Ok(([("hx-redirect", back)], StatusCode::OK).into_response());
    }
    Ok(Redirect::to(&back).into_response())
}

/// Unpairs a computer: its token stops working, its connection closes and
/// its Desktop contact method goes.
pub async fn unpair(s: &AppState, u: &User, device: &str) -> WebResult<()> {
    let db = &s.engine.db;
    let name = db::device(db, device).await?.map(|d| d.name);
    db::delete_device(db, device).await?;
    s.agents.unpaired(device);
    let change = json!({"unpaired": name});
    db::audit(
        db,
        s.engine.now(),
        Some(u.person.id),
        "device",
        device,
        &change,
    )
    .await?;
    Ok(())
}

pub struct ComputerRow {
    pub d: Device,
    pub status: String,
    pub online: bool,
    pub about: String,
}

/// "Online · in use", "Offline · last seen Dec 10, 5:31 PM".
pub fn computer_row(s: &AppState, d: Device) -> ComputerRow {
    let live = s.agents.live(&d.id);
    let status = match (live, d.last_seen_at) {
        (Some(l), _) if l.in_use => "Online · in use".to_string(),
        (Some(_), _) => "Online · idle".to_string(),
        (None, Some(at)) => format!("Offline · last seen {}", date_time(at)),
        (None, None) => "Never connected".to_string(),
    };
    let mut about = vec![d.os_name().to_string()];
    if let Some(v) = &d.version {
        about.push(format!("agent {v}"));
    }
    if d.has_stream_deck {
        about.push("Stream Deck".into());
    }
    about.push(format!("paired {}", date_time(d.paired_at)));
    ComputerRow {
        online: live.is_some(),
        about: about.join(" · "),
        status,
        d,
    }
}

#[derive(Template)]
#[template(path = "pair.html")]
struct PairPage {
    l: Layout,
    p: Person,
    base: String,
    computers: Vec<ComputerRow>,
}

async fn pair_page(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    let computers = db::devices(&s.engine.db, Some(id))
        .await?
        .into_iter()
        .map(|d| computer_row(&s, d))
        .collect();
    Ok(render(&PairPage {
        l: u.layout("people", format!("Pair a computer for {}", p.name)),
        base: s.engine.public_url.clone(),
        computers,
        p,
    }))
}
