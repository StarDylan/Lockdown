//! A person's presence (notifications.md, "Presence"): which Home Assistant
//! entity says they're home, awake or in a meeting, and what it says now.
//! At a computer comes from the desktop agents.

use super::people::load;
use super::{form_values, St, User, WebResult};
use crate::db::{self, CatalogItem};
use crate::model::Signal;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};

/// The signals HA can answer.
pub const FROM_HA: [Signal; 3] = [Signal::Home, Signal::Awake, Signal::InMeeting];

/// One signal on the Presence tab.
pub struct SourceRow {
    pub key: &'static str,
    pub label: &'static str,
    pub entity: String,
    pub yes: String,
    /// What HA last said, or "" when it hasn't.
    pub state: String,
}

/// One line of the "Right now" panel: the signal, what's known, and a class.
pub struct NowRow {
    pub label: &'static str,
    pub value: String,
    pub class: &'static str,
}

pub struct Presence {
    pub rows: Vec<SourceRow>,
    pub now: Vec<NowRow>,
    pub entities: Vec<CatalogItem>,
    pub connected: bool,
}

pub async fn presence(s: &super::AppState, person: i64) -> anyhow::Result<Presence> {
    let db = &s.engine.db;
    let sources = db::presence_sources(db, Some(person)).await?;
    let connected = s.ha.is_connected();
    let mut rows = vec![];
    let mut now = vec![];
    for sig in FROM_HA {
        let src = sources.iter().find(|p| p.signal == sig.as_str());
        let state = src
            .and_then(|p| s.ha.state(&p.entity_id))
            .unwrap_or_default();
        let (value, class) = match (src, s.engine.presence.signal(person, sig).await) {
            (None, _) => ("Not set up".to_string(), "muted"),
            (Some(_), Some(true)) => ("Yes".into(), "ok"),
            (Some(_), Some(false)) => ("No".into(), ""),
            (Some(p), None) if !connected => (
                format!("Unknown: Home Assistant isn't connected ({})", p.entity_id),
                "muted",
            ),
            (Some(p), None) => (format!("Unknown: no state from {}", p.entity_id), "muted"),
        };
        now.push(NowRow {
            label: sig.phrase(true),
            value,
            class,
        });
        rows.push(SourceRow {
            key: sig.as_str(),
            label: sig.phrase(true),
            entity: src.map(|p| p.entity_id.clone()).unwrap_or_default(),
            yes: src.map(|p| p.yes_states.clone()).unwrap_or_default(),
            state,
        });
    }
    now.push(NowRow {
        label: Signal::AtComputer.phrase(true),
        value: match s.agents.at_computer(person) {
            None => "Unknown: no computer is paired".into(),
            Some(true) => "Yes (a paired computer is in use)".into(),
            Some(false) => "No (no paired computer is in use)".into(),
        },
        class: "muted",
    });
    let entities = db::ha_link(db).await?.catalog.entities;
    Ok(Presence {
        rows,
        now,
        entities,
        connected,
    })
}

/// Saves the Presence tab: `entity_<signal>` and `yes_<signal>` for each.
pub async fn save(State(s): St, u: User, Path(id): Path<i64>, body: Bytes) -> WebResult<Response> {
    load(&s, &u, id, true).await?;
    let one = |k: String| form_values(&body, &k).pop().unwrap_or_default();
    for sig in FROM_HA {
        let entity = one(format!("entity_{}", sig.as_str()));
        let entity = entity.trim().chars().take(200).collect::<String>();
        let mut yes = one(format!("yes_{}", sig.as_str())).trim().to_string();
        if yes.is_empty() {
            yes = db::default_yes(&entity).to_string();
        }
        db::set_presence_source(&s.engine.db, id, sig, &entity, &yes).await?;
    }
    s.ha.refresh_watch().await?;
    Ok(Redirect::to(&format!("/people/{id}?tab=presence")).into_response())
}
