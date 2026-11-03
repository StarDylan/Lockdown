//! Settings (connections, test alarms, sync) and the audit log.

use super::{render, Layout, St, User, WebResult};
use crate::db;
use crate::engine::Actor;
use crate::maintenance;
use crate::time::date_time;
use askama::Template;
use axum::extract::{Form, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use lockdown_protocol::Level;
use std::sync::atomic::Ordering;

#[derive(Template)]
#[template(path = "settings.html")]
struct SettingsPage {
    l: Layout,
    ha: String,
    ha_ok: bool,
    mqtt: String,
    mqtt_ok: bool,
    grafana: String,
    grafana_ok: bool,
    hub_url: String,
    public_url: String,
    /// (slug, name) of every escalation policy, for drills.
    policies: Vec<(String, String)>,
    levels: Vec<(String, String)>,
    version: &'static str,
    computers: Vec<super::devices::ComputerView>,
    backups: (String, bool),
}

pub async fn settings(State(s): St, u: User) -> WebResult<Html<String>> {
    let ha_ok = s.ha.connected.load(Ordering::SeqCst);
    let ha = if !s.ha.configured.load(Ordering::SeqCst) {
        "Not set up: set HA_URL and HA_TOKEN.".to_string()
    } else if ha_ok {
        format!(
            "Connected · {} entities · {} notify services",
            s.ha.entities().len(),
            s.ha.notify_services().len()
        )
    } else {
        "Not connected (retrying).".to_string()
    };
    let mqtt_ok = s.mqtt_connected.load(Ordering::SeqCst);
    let st = s.sync.status.lock().unwrap().clone();
    let grafana_ok = s.grafana_configured
        && st.last_ok.is_some()
        && st
            .last_error
            .as_ref()
            .is_none_or(|(at, _)| Some(*at) < st.last_ok);
    let grafana = if !s.grafana_configured {
        "Not set up: set GRAFANA_URL and GRAFANA_TOKEN.".to_string()
    } else {
        match (&st.last_ok, &st.last_error) {
            (_, Some((at, e))) if !grafana_ok => format!("Failed at {}: {e}", date_time(*at)),
            (Some(at), _) => format!("Working · last checked {}", date_time(*at)),
            _ => "Not checked yet.".into(),
        }
    };
    Ok(render(&SettingsPage {
        l: u.page("settings", "Settings"),
        ha,
        ha_ok,
        mqtt: if mqtt_ok {
            "Connected".into()
        } else {
            "Not connected (or MQTT_URL not set).".into()
        },
        mqtt_ok,
        grafana,
        grafana_ok,
        hub_url: s.sync.hub_url.clone(),
        public_url: s.public_url.clone(),
        policies: db::policies(&s.engine.db)
            .await?
            .into_iter()
            .map(|p| (p.slug, p.name))
            .collect(),
        levels: Level::ALL
            .iter()
            .rev()
            .map(|l| (l.label().to_string(), l.to_string()))
            .collect(),
        version: env!("CARGO_PKG_VERSION"),
        computers: super::devices::computers(&s, &u).await?,
        backups: maintenance::describe(maintenance::last_run(&s.engine.db).await.as_ref()),
    }))
}

#[derive(serde::Deserialize)]
pub struct DrillForm {
    level: String,
    policy: String,
}

pub async fn drill(State(s): St, u: User, Form(f): Form<DrillForm>) -> WebResult<Response> {
    let level: Level = f.level.parse().unwrap_or(Level::Low);
    let id = s
        .engine
        .drill(
            level,
            Some(&f.policy),
            &Actor::person(&u.person.id, "hub page"),
        )
        .await?;
    Ok(Redirect::to(&format!("/alarms/{id}")).into_response())
}

pub async fn sync_now(State(s): St, u: User) -> WebResult<Response> {
    u.require_admin()?;
    let r = async {
        s.sync.sync_contact_point().await?;
        s.sync.reconcile().await
    }
    .await;
    s.sync.record(r.err().map(|e| format!("{e:#}")));
    Ok(Redirect::to("/settings").into_response())
}

pub struct AuditView {
    pub at: String,
    pub who: String,
    pub what: String,
    pub change: String,
}

#[derive(Template)]
#[template(path = "audit.html")]
struct AuditPage {
    l: Layout,
    rows: Vec<AuditView>,
}

pub async fn audit(State(s): St, u: User) -> WebResult<Html<String>> {
    let names = super::alarms::names(&s.engine).await?;
    let rows = db::audit_log(&s.engine.db, 300)
        .await?
        .into_iter()
        .map(|r| AuditView {
            at: date_time(r.at),
            who: r
                .person_id
                .map(|p| names.get(&p).cloned().unwrap_or(p))
                .unwrap_or_else(|| "Lockdown".into()),
            what: format!("{} {}", r.entity, r.entity_id.unwrap_or_default()),
            change: r.change_json.chars().take(400).collect(),
        })
        .collect();
    Ok(render(&AuditPage {
        l: u.page("settings", "Audit log"),
        rows,
    }))
}
