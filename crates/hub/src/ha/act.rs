//! What Home Assistant asks of Lockdown: the `lockdown.trigger`,
//! `lockdown.acknowledge` and `lockdown.resolve` actions, and the
//! Acknowledge button on a phone notification (homeassistant.md).

use super::proto::parse_ack;
use crate::db::{self, Service};
use crate::engine::{Actor, Engine, IngestError};
use anyhow::Result;
use serde_json::{json, Map, Value};

/// The name HA's actions show under in the timeline when no person is known.
const HA: &str = "Home Assistant";

async fn find_service(engine: &Engine, v: &Value) -> Result<Service, String> {
    let fail = |e: anyhow::Error| format!("Lockdown couldn't read its services: {e}");
    let by_id = match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    };
    if let Some(id) = by_id {
        if let Some(s) = db::service(&engine.db, id).await.map_err(fail)? {
            return Ok(s);
        }
    }
    let name = v.as_str().unwrap_or_default().trim();
    if name.is_empty() {
        return Err("service is needed: a Lockdown service's name or ID".into());
    }
    db::service_by_name(&engine.db, name)
        .await
        .map_err(fail)?
        .ok_or_else(|| format!("there's no Lockdown service called {name:?}"))
}

/// Runs one action. The answer is the trigger API's answer, or an error
/// HA shows to whoever called the action.
pub async fn action(engine: &Engine, data: &Value) -> Result<Value, String> {
    let o = data
        .as_object()
        .ok_or("the action's data must be an object")?;
    let action = o.get("action").and_then(Value::as_str).unwrap_or("trigger");
    if action != "trigger" {
        if let Some(n) = o.get("incident").and_then(|v| match v {
            Value::String(s) => s.trim().trim_start_matches('#').parse().ok(),
            v => v.as_i64(),
        }) {
            return by_number(engine, action, n).await;
        }
    }
    let service = find_service(engine, o.get("service").unwrap_or(&Value::Null)).await?;
    let integration = db::ha_integration(&engine.db, service.id, engine.now())
        .await
        .map_err(|e| format!("Lockdown couldn't make the Home Assistant integration: {e}"))?;
    let mut body: Map<String, Value> = o
        .iter()
        .filter(|(k, _)| !matches!(k.as_str(), "service" | "incident" | "context"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if let Some(ctx) = o.get("context").filter(|c| c.is_string()) {
        body.entry("source").or_insert_with(|| ctx.clone());
    }
    let bytes = serde_json::to_vec(&body).unwrap_or_default();
    let ev = crate::api::parse(&bytes)?;
    match engine.ingest(&service, Some(&integration), ev).await {
        Ok(r) => Ok(crate::api::answer(engine, &r)),
        Err(IngestError::Invalid(why)) => Err(why),
        Err(IngestError::Internal(e)) => {
            tracing::error!("home assistant action failed: {e:#}");
            Err("something went wrong in Lockdown; the hub's log has the details".into())
        }
    }
}

async fn by_number(engine: &Engine, action: &str, n: i64) -> Result<Value, String> {
    let by = Actor::Source(HA.into());
    let done = match action {
        "acknowledge" => engine.acknowledge(&[n], &by, "").await,
        "resolve" => engine.resolve(&[n], &by, "").await,
        a => {
            return Err(format!(
                "action must be \"trigger\", \"acknowledge\" or \"resolve\", not {a:?}"
            ))
        }
    }
    .map_err(|e| format!("Lockdown couldn't change incident #{n}: {e}"))?;
    Ok(json!({
        "ok": true,
        "incident": n,
        "incident_url": engine.incident_url(n),
        "result": if done > 0 { action } else { "unchanged" },
    }))
}

/// A phone's Acknowledge button. The action ID names the incident and the
/// contact method, so it's acknowledged by that method's person.
pub async fn push_action(engine: &Engine, action: &str, device: Option<&str>) -> Result<()> {
    let Some((n, method)) = parse_ack(action) else {
        return Ok(());
    };
    let mut m = match method {
        Some(id) => db::contact_method(&engine.db, id).await?,
        None => None,
    };
    if m.is_none() {
        if let Some(d) = device.filter(|d| !d.is_empty()) {
            let address = format!("notify.mobile_app_{d}");
            m = db::contact_method_by_address(&engine.db, "push", &address).await?;
        }
    }
    let by = match m {
        Some(m) => match db::person(&engine.db, m.person_id).await? {
            Some(p) => Actor::Person(p),
            None => Actor::Source(HA.into()),
        },
        None => Actor::Source(HA.into()),
    };
    engine.acknowledge(&[n], &by, "").await?;
    Ok(())
}
