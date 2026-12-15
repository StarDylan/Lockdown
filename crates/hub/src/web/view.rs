//! What templates show, already formatted: 12-hour times, labels and CSS
//! classes, so the templates hold no logic.

use crate::db::{Alert, Incident, Integration, LogEntry};
use crate::time::{ago, clock_time, date_time, Millis};
use serde_json::Value;

/// The little coloured square that says where something came from.
pub struct SourceIcon {
    pub class: &'static str,
    pub letters: &'static str,
}

pub fn source_icon(kind: Option<&str>) -> SourceIcon {
    let (class, letters) = match kind {
        Some("grafana") => ("gf", "G"),
        Some("home_assistant") => ("ha", "HA"),
        Some("events_v2") => ("pd", "EV"),
        Some("manual") => ("mn", "LD"),
        _ => ("api", "API"),
    };
    SourceIcon { class, letters }
}

pub struct IncidentRow {
    pub number: i64,
    pub title: String,
    pub status: &'static str,
    pub status_label: &'static str,
    pub urgency: &'static str,
    pub urgency_label: &'static str,
    pub service_id: i64,
    pub service: String,
    pub created: String,
    pub created_ago: String,
    pub alerts: i64,
    pub last_note: String,
    pub icon: SourceIcon,
    pub source: String,
    pub open: bool,
    /// "Dylan, Sam"; filled in by `many`.
    pub assigned: String,
}

impl IncidentRow {
    pub fn new(i: &Incident, now: Millis) -> IncidentRow {
        let (status, urgency) = (i.status(), i.urgency());
        let kind = i
            .source_kind
            .as_deref()
            .or(i.source_name.as_deref().filter(|s| *s == "manual"));
        IncidentRow {
            number: i.number,
            title: i.title.clone(),
            status: status.as_str(),
            status_label: status.label(),
            urgency: urgency.as_str(),
            urgency_label: urgency.label(),
            service_id: i.service_id,
            service: i.service_name.clone(),
            created: date_time(i.created_at),
            created_ago: ago(i.created_at, now),
            alerts: i.alert_count,
            last_note: i.last_note.clone().unwrap_or_default(),
            icon: source_icon(kind),
            source: i.source_name.clone().unwrap_or_default(),
            open: i.is_open(),
            assigned: String::new(),
        }
    }

    /// Rows for a list, with who each is assigned to.
    pub async fn many(
        pool: &sqlx::SqlitePool,
        found: &[Incident],
        now: Millis,
    ) -> anyhow::Result<Vec<IncidentRow>> {
        let numbers: Vec<i64> = found.iter().map(|i| i.number).collect();
        let names = crate::db::assignee_names(pool, &numbers).await?;
        Ok(found
            .iter()
            .map(|i| {
                let mut r = IncidentRow::new(i, now);
                let mine: Vec<&str> = names
                    .iter()
                    .filter(|(n, _)| *n == i.number)
                    .map(|(_, name)| name.as_str())
                    .collect();
                r.assigned = mine.join(", ");
                r
            })
            .collect())
    }
}

pub struct AlertRow {
    pub status: String,
    pub status_label: &'static str,
    pub title: String,
    pub source: String,
    pub icon: SourceIcon,
    pub dedup: String,
    pub received: String,
    pub events: i64,
}

impl AlertRow {
    pub fn new(a: &Alert) -> AlertRow {
        AlertRow {
            status_label: if a.status == "resolved" {
                "Resolved"
            } else {
                "Triggered"
            },
            status: a.status.clone(),
            title: a.title.clone(),
            source: a
                .integration_name
                .clone()
                .unwrap_or_else(|| a.source.clone()),
            icon: source_icon(a.integration_kind.as_deref().or(Some(a.source.as_str()))),
            dedup: a.dedup_key.clone(),
            received: clock_time(a.created_at),
            events: a.event_count,
        }
    }
}

pub struct LogRow {
    pub id: i64,
    pub time: String,
    /// The dot's colour, and the row's for skips and failures.
    pub dot: &'static str,
    /// "Skipped" or "Failed", called out on the row; empty otherwise.
    pub flag: &'static str,
    pub text: String,
    pub detail: String,
    pub is_note: bool,
    /// The signed-in person wrote this note, so they can edit it (V47).
    pub mine: bool,
    /// "Edited 2:14 PM", for a changed note.
    pub edited: String,
    pub by: String,
}

impl LogRow {
    pub fn new(l: &LogEntry, me: i64) -> LogRow {
        let (dot, flag) = match l.kind.as_str() {
            "triggered" | "unacknowledged" => ("red", ""),
            "acknowledged" | "alert_added" | "alert_updated" => ("amber", ""),
            "resolved" | "alert_resolved" => ("green", ""),
            "note" => ("blue", ""),
            "notified" => ("teal", ""),
            // Someone may not have been told: these stand out (V48).
            "notify_skipped" => ("skipped", "Skipped"),
            "notify_failed" => ("failed", "Failed"),
            "assign_skipped" => ("skipped", "Skipped"),
            "held" => ("skipped", "Waiting"),
            _ => ("", ""),
        };
        let is_note = l.kind == "note";
        LogRow {
            id: l.id,
            time: clock_time(l.at),
            dot,
            flag,
            text: l.text.clone(),
            detail: l.detail.clone().unwrap_or_default(),
            is_note,
            mine: is_note && l.person_id == Some(me),
            edited: l
                .edited_at
                .map(|t| format!("edited {}", clock_time(t)))
                .unwrap_or_default(),
            by: l.person_name.clone().unwrap_or_default(),
        }
    }
}

pub struct IntegrationRow {
    pub id: i64,
    pub service_id: i64,
    pub service: String,
    pub name: String,
    pub kind_label: &'static str,
    pub icon: SourceIcon,
    pub key_hint: String,
    pub last_event: String,
    /// It has never sent anything, which usually means it isn't set up yet.
    pub never: bool,
    /// "Heartbeats only, expected every 2 hours", or empty.
    pub watch: String,
    /// It's expected to send something and has gone quiet (V61).
    pub overdue: bool,
    pub expect_every_hours: i64,
    pub heartbeat_only: bool,
}

impl IntegrationRow {
    pub fn new(i: &Integration, service: &str, now: crate::time::Millis) -> IntegrationRow {
        let every = match i.expect_every_hours {
            0 => String::new(),
            1 => "expected every hour".into(),
            h => format!("expected every {h} hours"),
        };
        let watch = match (i.heartbeat_only, every.is_empty()) {
            (true, true) => "Heartbeats only".into(),
            (true, false) => format!("Heartbeats only, {every}"),
            (false, true) => String::new(),
            (false, false) => format!("Alerts, {every}"),
        };
        IntegrationRow {
            id: i.id,
            service_id: i.service_id,
            service: service.into(),
            name: i.name.clone(),
            kind_label: i.kind_label(),
            icon: source_icon(Some(&i.kind)),
            key_hint: i.key_hint.clone(),
            last_event: i
                .last_event_at
                .map(date_time)
                .unwrap_or_else(|| "Never".into()),
            never: i.last_event_at.is_none(),
            watch,
            overdue: i.overdue(now).is_some(),
            expect_every_hours: i.expect_every_hours,
            heartbeat_only: i.heartbeat_only,
        }
    }
}

/// Key and value pairs from an alert's details, for the Source data panel.
pub fn details(v: &Value) -> Vec<(String, String)> {
    match v {
        Value::Object(m) => m
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string()),
                )
            })
            .collect(),
        Value::Null => vec![],
        other => vec![("details".into(), other.to_string())],
    }
}

/// (href, text) pairs from an alert's links.
pub fn links(json: &str) -> Vec<(String, String)> {
    let v: Vec<Value> = serde_json::from_str(json).unwrap_or_default();
    v.iter()
        .filter_map(|l| {
            let href = l.get("href")?.as_str()?.to_string();
            let text = l
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or(&href)
                .to_string();
            Some((href, text))
        })
        .collect()
}
