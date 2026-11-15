//! Alarms: the live list and one alarm's detail and timeline.

use super::{render, Layout, St, User, WebResult};
use crate::db::{self, AlarmRow};
use crate::engine::{ActionKind, Engine};
use crate::time::{clock_time, human_duration};
use anyhow::Result;
use askama::Template;
use axum::extract::State;
use axum::response::Html;
use lockdown_protocol::Level;
use std::collections::HashMap;

pub use super::alarm::detail;
pub use super::history::history;
pub use super::sheet::{act, note, sheet};

#[derive(Clone)]
pub struct Ack {
    pub name: String,
    /// "2:26 AM" once they've acked.
    pub acked: Option<String>,
    /// Why they haven't been told, if every notification to them failed.
    pub untold: Option<String>,
}

/// One alarm as a row on the list and the header of its page.
#[derive(Clone)]
pub struct Card {
    pub id: i64,
    pub title: String,
    pub level: i64,
    pub state: String,
    /// triggered | acknowledged | resolved | held, for styling.
    pub state_key: &'static str,
    /// "High priority".
    pub level_word: &'static str,
    pub drill: bool,
    pub acked_count: usize,
    /// "Layer 2 at 2:34 AM" while escalation is pending.
    pub next: String,
    /// How it ends: by the source recovering, or when someone acks.
    pub ends: &'static str,
    pub since: String,
    pub ago: String,
    pub policy: String,
    /// "layer 1 of 2".
    pub layer: String,
    pub people: Vec<Ack>,
    /// The main path (D58): Ack, then All clear. `ack` is set while this
    /// person hasn't acked; `clear` while All clear is possible.
    pub ack: bool,
    pub clear: bool,
    /// Everything else, for the More menu: (slug, label).
    pub more: Vec<(String, String)>,
    pub note: String,
    /// The rule's description ("7.2 °C in the garage freezer"), if any.
    pub description: String,
    /// While it's triggered: who couldn't be told, for its page and its
    /// row ("Nobody told"). Empty when everyone reached was told.
    pub warning: String,
    pub flag: String,
    /// A delivery failed, so the page opens the delivery list.
    pub failed: bool,
}

pub async fn names(engine: &Engine) -> Result<HashMap<String, String>> {
    Ok(db::people(&engine.db)
        .await?
        .into_iter()
        .map(|p| (p.id, p.name))
        .collect())
}

pub async fn card(engine: &Engine, a: &AlarmRow, me: &str) -> Result<Card> {
    let now = engine.clock.now();
    let names = names(engine).await?;
    let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_string());
    let acks = db::acks(&engine.db, a.id).await?;
    let mut ids: Vec<String> = db::alarm_people(&engine.db, a.id)
        .await?
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    ids.extend(acks.iter().map(|(p, _)| p.clone()));
    ids.sort();
    ids.dedup();
    let told = super::told::told(&engine.db, a).await?;
    let people: Vec<Ack> = ids
        .iter()
        .map(|id| {
            let acked = acks.iter().find(|(p, _)| p == id);
            Ack {
                name: name(id),
                acked: acked.map(|(_, at)| clock_time(*at)),
                untold: told.why_not(id).filter(|_| acked.is_none()),
            }
        })
        .collect();
    let policy = engine.policy(&a.policy).await?;
    let layer = match a.current_layer {
        n if n > 0 && policy.layers.len() > 1 => {
            format!("layer {n} of {}", policy.layers.len())
        }
        _ => String::new(),
    };
    let state = match (a.state.as_str(), a.held) {
        ("resolved", _) => match a.resolved_by.as_deref() {
            Some("all_clear") => "Resolved (All clear)".to_string(),
            Some("event_ack") => "Resolved (acknowledged event)".to_string(),
            Some("api") => "Resolved through the API".to_string(),
            _ => "Resolved by Grafana".to_string(),
        },
        (_, true) => "Quiet: depends on another active alarm".to_string(),
        ("triggered", _) => "Triggered".to_string(),
        _ => "Acknowledged".to_string(),
    };
    let state_key = match (a.state.as_str(), a.held) {
        ("resolved", _) => "resolved",
        (_, true) => "held",
        ("triggered", _) => "triggered",
        _ => "acknowledged",
    };
    let next = match engine.next_layer_due(a.id).await? {
        Some((n, due)) if state_key == "triggered" => {
            format!("Layer {n} at {}", clock_time(due))
        }
        _ => String::new(),
    };
    let acked_count = acks.len();
    let untold: Vec<String> = (people.iter())
        .filter(|p| p.untold.is_some() && state_key == "triggered")
        .map(|p| p.name.clone())
        .collect();
    let (warning, flag) = super::told::warning(&told, &untold);
    let description = serde_json::from_str::<crate::grafana::Labels>(&a.annotations_json)
        .ok()
        .and_then(|ann| ann.get("description").cloned())
        .unwrap_or_default();
    let allowed = engine.allowed_actions(a, me).await?;
    let more = allowed
        .iter()
        .filter(|k| !k.is_primary())
        .map(|k| (k.slug().to_string(), k.label().to_string()))
        .collect();
    Ok(Card {
        id: a.id,
        title: a.title.clone(),
        level: a.level,
        state,
        state_key,
        level_word: a.level().display_name(),
        drill: a.is_drill,
        acked_count,
        next,
        ends: if a.kind == "event" {
            "Ends when someone acknowledges it"
        } else {
            "Ends when the source recovers or on All clear"
        },
        since: clock_time(a.fired_at),
        ago: human_duration(a.resolved_at.unwrap_or(now) - a.fired_at),
        policy: policy.name,
        layer,
        people,
        ack: allowed.contains(&ActionKind::Ack),
        clear: allowed.contains(&ActionKind::AllClear),
        more,
        note: a.note.clone().unwrap_or_default(),
        description,
        warning,
        flag,
        failed: told.any_failed,
    })
}

#[derive(Template)]
#[template(path = "alarms.html")]
struct AlarmsPage {
    l: Layout,
    needs: Vec<Card>,
    acked: Vec<Card>,
    chips: Vec<(i64, String, usize)>,
    /// The highest level among the alarms that need attention (else all), for the strip.
    top: i64,
}

pub async fn index(State(s): St, u: User) -> WebResult<Html<String>> {
    let active = db::active_alarms(&s.engine.db).await?;
    let mut cards = vec![];
    for a in &active {
        cards.push(card(&s.engine, a, &u.person.id).await?);
    }
    let chips = Level::ALL
        .iter()
        .rev()
        .map(|l| {
            let n = active
                .iter()
                .filter(|a| a.level == i64::from(l.number()))
                .count();
            (i64::from(l.number()), l.code().to_string(), n)
        })
        .filter(|(_, _, n)| *n > 0)
        .collect();
    // Alarms that need attention first, then the highest level.
    let top = (cards.iter())
        .map(|c| (c.state_key == "triggered", c.level))
        .max()
        .map_or(0, |(_, l)| l);
    Ok(render(&AlarmsPage {
        l: u.page("alarms", "Alarms").live(),
        top,
        needs: cards
            .iter()
            .filter(|c| c.state_key == "triggered")
            .cloned()
            .collect(),
        acked: cards
            .into_iter()
            .filter(|c| c.state_key != "triggered")
            .collect(),
        chips,
    }))
}
