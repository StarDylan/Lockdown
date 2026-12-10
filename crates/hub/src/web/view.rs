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
        Some("drill") => ("dr", "DR"),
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
    pub priority: String,
    pub priority_class: String,
    pub drill: bool,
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
        let (status, urgency, priority) = (i.status(), i.urgency(), i.priority());
        let kind = if i.is_drill {
            Some("drill")
        } else {
            i.source_kind
                .as_deref()
                .or(i.source_name.as_deref().filter(|s| *s == "manual"))
        };
        IncidentRow {
            number: i.number,
            title: i.title.clone(),
            status: status.as_str(),
            status_label: status.label(),
            urgency: urgency.as_str(),
            urgency_label: urgency.label(),
            priority: priority.map(|p| p.label()).unwrap_or_default(),
            priority_class: priority.map(|p| format!("p{}", p.0)).unwrap_or_default(),
            drill: i.is_drill,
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
    pub time: String,
    pub dot: &'static str,
    pub text: String,
    pub detail: String,
    pub is_note: bool,
    pub by: String,
}

impl LogRow {
    pub fn new(l: &LogEntry) -> LogRow {
        let dot = match l.kind.as_str() {
            "triggered" | "unacknowledged" => "red",
            "acknowledged" => "amber",
            "resolved" | "alert_resolved" => "green",
            "alert_added" | "alert_updated" => "amber",
            "note" => "blue",
            _ => "",
        };
        LogRow {
            time: clock_time(l.at),
            dot,
            text: l.text.clone(),
            detail: l.detail.clone().unwrap_or_default(),
            is_note: l.kind == "note",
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
}

impl IntegrationRow {
    pub fn new(i: &Integration, service: &str) -> IntegrationRow {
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
