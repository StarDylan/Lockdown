//! How incidents look in the scripts API. Times are RFC 3339 in UTC, for
//! scripts; people see 12-hour times on the pages.

use crate::db::{self, Incident, IncidentFilter};
use crate::time::Millis;
use crate::web::AppState;
use anyhow::Result;
use chrono::{DateTime, SecondsFormat};
use serde_json::{json, Value};

pub fn time(ms: Option<Millis>) -> Value {
    ms.and_then(DateTime::from_timestamp_millis)
        .map(|t| json!(t.to_rfc3339_opts(SecondsFormat::Secs, true)))
        .unwrap_or(Value::Null)
}

fn base(s: &AppState, i: &Incident, assigned: Vec<String>) -> Value {
    json!({
        "number": i.number,
        "title": i.title,
        "status": i.status,
        "urgency": i.urgency,
        "priority": i.priority().map(|p| p.label()),
        "service": {"id": i.service_id, "name": i.service_name},
        "escalation_policy": i.policy_name,
        "assigned_to": assigned,
        "acknowledged_by": i.acknowledged_by_name,
        "created_at": time(Some(i.created_at)),
        "acknowledged_at": time(i.acknowledged_at),
        "resolved_at": time(i.resolved_at),
        "snoozed_until": time(i.snoozed_until),
        "merged_into": i.merged_into,
        "alert_count": i.alert_count,
        "is_drill": i.is_drill,
        "url": s.engine.incident_url(i.number),
    })
}

/// `{"incidents": [...]}`, newest first.
pub async fn many_json(s: &AppState, f: &IncidentFilter) -> Result<Value> {
    let db = &s.engine.db;
    let list = db::incidents(db, f).await?;
    let numbers: Vec<i64> = list.iter().map(|i| i.number).collect();
    let names = db::assignee_names(db, &numbers).await?;
    let out: Vec<Value> = list
        .iter()
        .map(|i| {
            let mine = names
                .iter()
                .filter(|(n, _)| *n == i.number)
                .map(|(_, name)| name.clone())
                .collect();
            base(s, i, mine)
        })
        .collect();
    Ok(json!({ "incidents": out }))
}

/// One incident; with `detail`, its alerts and timeline too.
pub async fn incident_json(s: &AppState, n: i64, detail: bool) -> Result<Option<Value>> {
    let db = &s.engine.db;
    let Some(i) = db::incident(db, n).await? else {
        return Ok(None);
    };
    let assigned = db::assignees(db, n)
        .await?
        .into_iter()
        .map(|a| a.name)
        .collect();
    let mut v = base(s, &i, assigned);
    if detail {
        let alerts: Vec<Value> = db::alerts_for(db, n)
            .await?
            .iter()
            .map(|a| {
                json!({
                    "id": a.id,
                    "title": a.title,
                    "status": a.status,
                    "dedup": a.dedup_key,
                    "source": a.integration_name.clone().unwrap_or_else(|| a.source.clone()),
                    "severity": a.severity,
                    "details": serde_json::from_str::<Value>(&a.details_json).unwrap_or(Value::Null),
                    "events": a.event_count,
                    "created_at": time(Some(a.created_at)),
                    "resolved_at": time(a.resolved_at),
                })
            })
            .collect();
        let log: Vec<Value> = db::timeline(db, n)
            .await?
            .iter()
            .map(|l| json!({"at": time(Some(l.at)), "kind": l.kind, "person": l.person_name, "text": l.text}))
            .collect();
        v["alerts"] = json!(alerts);
        v["timeline"] = json!(log);
    }
    Ok(Some(v))
}
