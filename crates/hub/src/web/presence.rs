//! What each person's Home Assistant entities say right now, for the
//! People pages and their entity pickers.

use super::{St, User};
use crate::db::{state_matches, PersonRow};
use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::json;

/// One presence source as the page shows it.
pub struct Source {
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub entity: String,
    pub states: String,
    pub now_state: String,
    /// "Yes", "No" or "Unknown".
    pub result: &'static str,
}

fn yes_no(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "Unknown",
    }
}

pub fn sources(s: &super::AppState, p: &PersonRow) -> Vec<Source> {
    let mk = |key, label, help, entity: &Option<String>, states: &str| {
        let entity = entity.clone().unwrap_or_default();
        let now = s.ha.state(&entity);
        let now_state = now.as_ref().map(|e| e.state.clone()).unwrap_or_default();
        let result = if entity.is_empty() {
            "Unknown"
        } else {
            yes_no(now.and_then(|e| state_matches(states, &e.state)))
        };
        Source {
            key,
            label,
            help,
            entity,
            states: states.to_string(),
            now_state,
            result,
        }
    };
    vec![
        mk("home", "Home", "Any entity whose state says they're home, e.g. person.dylan (home) or a binary_sensor (on).", &p.ha_home_entity, &p.home_states),
        mk("awake", "Awake", "Any entity whose state says they're awake, e.g. an input_boolean (on), or the iPhone Focus sensor (off while no Focus is on).", &p.ha_awake_entity, &p.awake_states),
        mk("meeting", "In a meeting", "Any entity that's on during meetings, e.g. calendar.work from the Google Calendar integration, or a template binary_sensor.", &p.ha_calendar_entity, &p.meeting_states),
    ]
}

#[derive(Deserialize)]
pub struct EntityQuery {
    entity: String,
    #[serde(default)]
    states: String,
}

/// What an entity says right now, for the pickers on the person page.
pub async fn entity_state(
    State(s): St,
    _u: User,
    Query(q): Query<EntityQuery>,
) -> Json<serde_json::Value> {
    match s.ha.state(q.entity.trim()) {
        Some(e) => Json(json!({
            "found": true,
            "state": e.state,
            "name": e.name,
            "result": yes_no(state_matches(&q.states, &e.state)),
        })),
        None => Json(json!({ "found": false })),
    }
}
