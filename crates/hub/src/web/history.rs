//! History: past alarms, filterable by level, person and time, with time
//! to ack and resolve, and which alarms fire most often.

use super::alarms::names;
use super::{render, Layout, St, User, WebResult};
use crate::db::{self, AlarmRow};
use crate::time::{date_time, human_duration, MINUTE};
use axum::extract::{Query, State};
use axum::response::Html;
use lockdown_protocol::Level;
use serde::Deserialize;

pub struct Row {
    pub id: i64,
    pub title: String,
    pub level: i64,
    pub level_name: String,
    pub drill: bool,
    pub fired: String,
    pub to_ack: String,
    pub to_resolve: String,
    pub ended: String,
}

#[derive(askama::Template)]
#[template(path = "history.html")]
struct HistoryPage {
    l: Layout,
    rows: Vec<Row>,
    top: Vec<(String, i64)>,
    levels: Vec<(String, String)>,
    people: Vec<(String, String)>,
    days_options: Vec<(String, String)>,
    f_level: String,
    f_person: String,
    f_days: String,
}

#[derive(Deserialize, Default)]
pub struct Filter {
    #[serde(default)]
    level: String,
    #[serde(default)]
    person: String,
    #[serde(default)]
    days: String,
}

pub async fn history(State(s): St, u: User, Query(f): Query<Filter>) -> WebResult<Html<String>> {
    let now = s.engine.clock.now();
    let days: i64 = f.days.parse().unwrap_or(30);
    let since = now - days * 24 * 60 * MINUTE;
    let level: Option<i64> = f.level.parse().ok();
    let person = Some(f.person.clone()).filter(|p| !p.is_empty());
    let alarms: Vec<AlarmRow> = sqlx::query_as(&format!(
        "SELECT {} FROM alarms a WHERE fired_at >= ?
           AND (? IS NULL OR level = ?)
           AND (? IS NULL OR person = ? OR EXISTS (SELECT 1 FROM deliveries d WHERE d.alarm_id = a.id AND d.person_id = ?))
         ORDER BY fired_at DESC LIMIT 300",
        db::ALARM_COLS
    ))
    .bind(since)
    .bind(level)
    .bind(level)
    .bind(&person)
    .bind(&person)
    .bind(&person)
    .fetch_all(&s.engine.db)
    .await
    .map_err(anyhow::Error::from)?;
    let ago = |from: i64, to: Option<i64>| {
        to.map(|t| human_duration(t - from))
            .unwrap_or_else(|| "—".into())
    };
    let rows = alarms
        .iter()
        .map(|a| Row {
            id: a.id,
            title: a.title.clone(),
            level: a.level,
            level_name: a.level().display_name().into(),
            drill: a.is_drill,
            fired: date_time(a.fired_at),
            to_ack: ago(a.fired_at, a.first_acked_at),
            to_resolve: ago(a.fired_at, a.resolved_at),
            ended: match (a.state.as_str(), a.resolved_by.as_deref()) {
                ("resolved", Some("all_clear")) => "All clear".into(),
                ("resolved", Some("event_ack")) => "Acknowledged".into(),
                ("resolved", _) => "Grafana".into(),
                _ => "Active".into(),
            },
        })
        .collect();
    let top: Vec<(String, i64)> = sqlx::query_as(
        "SELECT alertname, COUNT(*) AS n FROM alarms WHERE fired_at >= ? AND is_drill = 0
         GROUP BY alertname ORDER BY n DESC LIMIT 5",
    )
    .bind(since)
    .fetch_all(&s.engine.db)
    .await
    .map_err(anyhow::Error::from)?;
    let mut people: Vec<(String, String)> = names(&s.engine).await?.into_iter().collect();
    people.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(render(&HistoryPage {
        l: u.page("history", "History"),
        rows,
        top,
        levels: Level::ALL
            .iter()
            .rev()
            .map(|l| (l.number().to_string(), l.to_string()))
            .collect(),
        people,
        days_options: [
            ("1", "Last day"),
            ("7", "Last week"),
            ("30", "Last 30 days"),
            ("365", "Last year"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect(),
        f_level: f.level,
        f_person: f.person,
        f_days: days.to_string(),
    }))
}
