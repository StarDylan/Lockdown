//! Routes (steps from Grafana, plus the hub's raise and ack-timeout
//! settings), Settings (connections, test alarms, sync) and the audit log.

use super::{render, Layout, St, User, WebResult};
use crate::db;
use crate::engine::Actor;
use crate::maintenance;
use crate::time::{date_time, format_duration};
use askama::Template;
use axum::extract::{Form, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use lockdown_protocol::Level;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

pub struct StepRow {
    pub n: usize,
    pub when: String,
    pub chain: String,
    pub repeat: String,
    /// Mute and active timings from Grafana, e.g. "muted: nights".
    pub quiet: String,
    pub raise: String,
}

pub struct RouteRow {
    pub name: String,
    pub steps: Vec<StepRow>,
    pub ack_timeout: String,
}

#[derive(Template)]
#[template(path = "routes.html")]
struct RoutesPage {
    l: Layout,
    routes: Vec<RouteRow>,
    from_grafana: bool,
    levels: Vec<(String, String)>,
    saved: bool,
}

fn dur(ms: i64) -> String {
    format_duration(Duration::from_millis(ms.max(0) as u64))
}

async fn routes_page(s: &super::AppState, u: &User, saved: bool) -> WebResult<Html<String>> {
    let list = s.engine.routes_list();
    let from_grafana = list.iter().any(|r| r.from_grafana);
    let mut routes = vec![];
    for r in list {
        let set = db::route_settings(&s.engine.db, &r.def.name).await?;
        let mut steps = vec![];
        for (i, st) in r.def.steps.iter().enumerate() {
            steps.push(StepRow {
                n: i + 1,
                when: if st.delay == 0 {
                    "right away".into()
                } else {
                    format!("after {}", dur(st.delay))
                },
                chain: s.engine.chain_name(&st.chain_slug).await,
                repeat: dur(st.repeat),
                quiet: quiet_text(&st.quiet),
                raise: set
                    .raises
                    .get(&(i + 1))
                    .map(|l| l.to_string())
                    .unwrap_or_default(),
            });
        }
        routes.push(RouteRow {
            name: r.def.name,
            steps,
            ack_timeout: set
                .ack_timeout_minutes
                .map(|m| m.to_string())
                .unwrap_or_default(),
        });
    }
    Ok(render(&RoutesPage {
        l: u.page("routes", "Routes"),
        routes,
        from_grafana,
        levels: Level::ALL
            .iter()
            .map(|l| (l.number().to_string(), l.to_string()))
            .collect(),
        saved,
    }))
}

pub async fn routes(State(s): St, u: User) -> WebResult<Html<String>> {
    routes_page(&s, &u, false).await
}

/// Form fields: `timeout:<route>` (minutes) and `raise:<route>:<step>` (level).
pub async fn save_routes(
    State(s): St,
    u: User,
    Form(raw): Form<Vec<(String, String)>>,
) -> WebResult<Html<String>> {
    u.require_admin()?;
    let mut timeouts: HashMap<String, Option<i64>> = HashMap::new();
    let mut raises: HashMap<String, HashMap<usize, u8>> = HashMap::new();
    for (k, v) in &raw {
        if let Some(route) = k.strip_prefix("timeout:") {
            timeouts.insert(route.into(), v.trim().parse().ok().filter(|m: &i64| *m > 0));
        } else if let Some(rest) = k.strip_prefix("raise:") {
            let Some((route, step)) = rest.rsplit_once(':') else {
                continue;
            };
            let entry = raises.entry(route.into()).or_default();
            if let (Ok(step), Ok(level)) = (step.parse(), v.parse::<u8>()) {
                entry.insert(step, level.min(5));
            }
        }
    }
    for (route, timeout) in &timeouts {
        let r = raises.remove(route).unwrap_or_default();
        db::save_route_settings(&s.engine.db, route, *timeout, &r).await?;
        db::audit(
            &s.engine.db,
            s.engine.clock.now(),
            Some(&u.person.id),
            "route",
            route,
            &json!({ "ack_timeout_minutes": timeout, "raises": r }),
        )
        .await?;
    }
    routes_page(&s, &u, true).await
}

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
    routes: Vec<String>,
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
        routes: s
            .engine
            .routes_list()
            .into_iter()
            .map(|r| r.def.name)
            .collect(),
        levels: Level::ALL
            .iter()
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
    route: String,
}

pub async fn drill(State(s): St, u: User, Form(f): Form<DrillForm>) -> WebResult<Response> {
    let level: Level = f.level.parse().unwrap_or(Level::Notice);
    let id = s
        .engine
        .drill(
            level,
            Some(&f.route),
            &Actor::person(&u.person.id, "hub page"),
        )
        .await?;
    Ok(Redirect::to(&format!("/alarms/{id}")).into_response())
}

pub async fn sync_now(State(s): St, u: User) -> WebResult<Response> {
    u.require_admin()?;
    let r = async {
        s.sync.sync_chains().await?;
        s.sync.refresh_routes().await?;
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

/// "muted: nights · only during: office", or empty.
fn quiet_text(q: &crate::quiet::StepQuiet) -> String {
    let mut parts = vec![];
    if !q.mute.is_empty() {
        parts.push(format!("muted: {}", q.mute.join(", ")));
    }
    if !q.active.is_empty() {
        parts.push(format!("only during: {}", q.active.join(", ")));
    }
    parts.join(" · ")
}
