//! The hub's one port: Grafana's webhook, `/metrics`, a JSON API and a
//! minimal read-only page. The full hub web page is Phase 2.
//!
//! Until Phase 2 adds sign-in, the API needs the admin token
//! (`lockdown-hub token` prints it).

use crate::db;
use crate::engine::{Action, Actor, Engine, IncomingAlert, Source};
use crate::grafana::WebhookPayload;
use crate::routing::{AlarmCtx, Chain};
use crate::sync::Sync;
use crate::time::{clock_time, clock_time_seconds, date_time, human_duration};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use lockdown_protocol::Level;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct AppState {
    pub engine: Arc<Engine>,
    pub sync: Arc<Sync>,
    pub webhook_secret: String,
    pub api_token: String,
}

type St = State<Arc<AppState>>;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/alarms/{id}", get(alarm_page))
        .route("/healthz", get(|| async { "ok" }))
        .route("/metrics", get(metrics))
        .route("/hooks/grafana/{slug}", post(grafana_hook))
        .route("/api/alarms", get(api_alarms))
        .route("/api/alarms/{id}", get(api_alarm))
        .route("/api/alarms/{id}/actions", post(api_action))
        .route("/api/drill", post(api_drill))
        .route("/api/people", get(api_people))
        .route("/api/people/{id}", put(api_put_person))
        .route("/api/chains", get(api_chains))
        .route("/api/chains/{slug}", put(api_put_chain))
        .route("/api/chains/{slug}/preview", post(api_preview))
        .route("/api/sync", post(api_sync))
        .with_state(state)
}

pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError(StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}

type ApiResult<T> = Result<T, ApiError>;

fn bearer_ok(headers: &HeaderMap, expected: &str) -> bool {
    let Some(v) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some(token) = v.strip_prefix("Bearer ") else {
        return false;
    };
    // Constant-time compare.
    token.len() == expected.len()
        && token
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

fn require_api(s: &AppState, headers: &HeaderMap) -> ApiResult<()> {
    if bearer_ok(headers, &s.api_token) {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "missing or wrong API token".into(),
        ))
    }
}

async fn grafana_hook(
    State(s): St,
    Path(slug): Path<String>,
    headers: HeaderMap,
    Json(body): Json<WebhookPayload>,
) -> ApiResult<Json<Value>> {
    if !bearer_ok(&headers, &s.webhook_secret) {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "wrong webhook credentials".into(),
        ));
    }
    let mut ids = vec![];
    for a in body.alerts {
        let firing = a.status == "firing";
        let id = s
            .engine
            .alert(IncomingAlert {
                labels: a.labels,
                annotations: a.annotations,
                fingerprint: a.fingerprint,
                firing,
                source: Source::Webhook {
                    chain: slug.clone(),
                },
            })
            .await?;
        ids.extend(id);
    }
    Ok(Json(json!({ "alarms": ids })))
}

async fn metrics(State(s): St) -> ApiResult<Response> {
    let body = crate::metrics::render(&s.engine).await?;
    Ok(([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body).into_response())
}

async fn api_alarms(State(s): St, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    Ok(Json(json!({
        "active": db::active_alarms(&s.engine.db).await?,
        "recent": db::recent_alarms(&s.engine.db, 50).await?,
    })))
}

async fn alarm_json(engine: &Engine, id: i64) -> ApiResult<Value> {
    let alarm = db::alarm(&engine.db, id)
        .await?
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no alarm {id}")))?;
    Ok(json!({
        "alarm": alarm,
        "acks": db::acks(&engine.db, id).await?,
        "events": db::alarm_events(&engine.db, id).await?,
        "deliveries": db::deliveries(&engine.db, id).await?,
    }))
}

async fn api_alarm(
    State(s): St,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    Ok(Json(alarm_json(&s.engine, id).await?))
}

#[derive(Deserialize)]
struct ActionBody {
    /// The person acting.
    person: String,
    #[serde(flatten)]
    action: Action,
}

async fn api_action(
    State(s): St,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<ActionBody>,
) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    if db::person(&s.engine.db, &body.person).await?.is_none() {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("no person {:?}", body.person),
        ));
    }
    s.engine
        .act(id, body.action, &Actor::person(&body.person, "API"))
        .await?;
    Ok(Json(alarm_json(&s.engine, id).await?))
}

#[derive(Deserialize)]
struct DrillBody {
    level: String,
    route: Option<String>,
    person: Option<String>,
}

async fn api_drill(
    State(s): St,
    headers: HeaderMap,
    Json(b): Json<DrillBody>,
) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    let level: Level = b
        .level
        .parse()
        .map_err(|e: lockdown_protocol::UnknownLevel| anyhow::anyhow!(e))?;
    let by = Actor {
        person: b.person,
        device: None,
        via: Some("API".into()),
    };
    let id = s.engine.drill(level, b.route.as_deref(), &by).await?;
    Ok(Json(json!({ "alarm": id })))
}

async fn api_people(State(s): St, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    let people = db::people(&s.engine.db).await?;
    let with_presence: Vec<Value> = people
        .into_iter()
        .map(|p| {
            let presence = s.engine.presence.get(&p.id);
            json!({ "person": p, "presence": presence })
        })
        .collect();
    Ok(Json(json!(with_presence)))
}

#[derive(Deserialize)]
struct PersonBody {
    name: String,
    ha_person_entity: Option<String>,
    ha_notify_service: Option<String>,
    ha_awake_entity: Option<String>,
    ha_calendar_entity: Option<String>,
    roles: Option<Vec<String>>,
}

async fn api_put_person(
    State(s): St,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<PersonBody>,
) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    let p = db::PersonRow {
        id: id.clone(),
        name: b.name,
        ha_person_entity: b.ha_person_entity,
        ha_notify_service: b.ha_notify_service,
        ha_awake_entity: b.ha_awake_entity,
        ha_calendar_entity: b.ha_calendar_entity,
        roles: b.roles.unwrap_or_else(|| vec!["member".into()]).join(","),
    };
    let now = s.engine.clock.now();
    db::upsert_person(&s.engine.db, &p, now).await?;
    db::audit(&s.engine.db, now, None, "person", &id, &json!(p)).await?;
    Ok(Json(json!(p)))
}

async fn api_chains(State(s): St, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    Ok(Json(json!(db::chain_rows(&s.engine.db).await?)))
}

async fn api_put_chain(
    State(s): St,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Json(mut c): Json<Chain>,
) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    if !slug
        .chars()
        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        || slug.is_empty()
    {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "a chain slug uses only a-z, 0-9 and -".into(),
        ));
    }
    c.slug = slug.clone();
    let existing = db::chain_rows(&s.engine.db).await?;
    let builtin = existing.iter().any(|r| r.slug == slug && r.builtin);
    db::save_chain(&s.engine.db, &c, builtin).await?;
    db::audit(
        &s.engine.db,
        s.engine.clock.now(),
        None,
        "chain",
        &slug,
        &json!(c),
    )
    .await?;
    let synced = match s.sync.sync_chain(&c).await {
        Ok(()) => json!(true),
        Err(e) => json!(format!("{e:#}")),
    };
    Ok(Json(json!({ "chain": c, "synced": synced })))
}

#[derive(Deserialize)]
struct PreviewBody {
    #[serde(default = "warning")]
    level: String,
    person: Option<String>,
    backup: Option<String>,
}

fn warning() -> String {
    "warning".into()
}

async fn api_preview(
    State(s): St,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Json(b): Json<PreviewBody>,
) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    let chain = db::chains(&s.engine.db)
        .await?
        .into_iter()
        .find(|c| c.slug == slug)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no chain {slug}")))?;
    let level: Level = b
        .level
        .parse()
        .map_err(|e: lockdown_protocol::UnknownLevel| anyhow::anyhow!(e))?;
    let r = s
        .engine
        .preview(
            &chain,
            &AlarmCtx {
                level,
                person: b.person,
                backup: b.backup,
            },
        )
        .await?;
    Ok(Json(json!(r)))
}

async fn api_sync(State(s): St, headers: HeaderMap) -> ApiResult<Json<Value>> {
    require_api(&s, &headers)?;
    s.sync.sync_chains().await?;
    s.sync.refresh_routes().await?;
    s.sync.reconcile().await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------------------------------------------------------- pages

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn page(title: &str, body: &str) -> Html<String> {
    Html(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="refresh" content="15">
<title>{t}</title>
<style>
:root{{color-scheme:light dark;--bg:#fff;--fg:#111;--muted:#666;--line:#ddd;--l1:#4a7;--l2:#c90;--l3:#e70;--l4:#d22}}
@media (prefers-color-scheme:dark){{:root{{--bg:#111;--fg:#eee;--muted:#999;--line:#333}}}}
body{{background:var(--bg);color:var(--fg);font:16px/1.45 system-ui,sans-serif;margin:0 auto;max-width:44rem;padding:16px}}
h1{{font-size:1.3rem}} a{{color:inherit}} .muted{{color:var(--muted)}}
.alarm{{border:1px solid var(--line);border-left-width:6px;border-radius:6px;padding:10px 12px;margin:10px 0}}
.lvl0,.lvl1{{border-left-color:var(--l1)}} .lvl2{{border-left-color:var(--l2)}} .lvl3{{border-left-color:var(--l3)}} .lvl4{{border-left-color:var(--l4)}}
.drill{{font-weight:700;letter-spacing:.05em}} ol{{padding-left:1.2rem}} li{{margin:4px 0}}
</style></head><body>{body}
<p class="muted">Read-only view. The full hub page (sign-in and actions) arrives in Phase 2.</p>
</body></html>"#,
        t = esc(title)
    ))
}

fn alarm_card(a: &db::AlarmRow, now: i64) -> String {
    let lvl = a.level();
    let drill = if a.is_drill {
        r#"<span class="drill">DRILL</span> · "#
    } else {
        ""
    };
    let state = match (a.state.as_str(), a.waiting, a.held) {
        (_, _, true) => "quiet (depends on another alarm)".to_string(),
        ("triggered", true, _) => "triggered · waiting for someone".to_string(),
        (s, _, _) => s.to_string(),
    };
    format!(
        r#"<div class="alarm lvl{n}"><a href="/alarms/{id}"><strong>{drill}{title}</strong></a><br>
<span class="muted">{lvl} · {state} · since {at} ({ago}) · route {route}</span></div>"#,
        n = lvl.number(),
        id = a.id,
        title = esc(&a.title),
        at = clock_time(a.fired_at),
        ago = human_duration(now - a.fired_at),
        route = esc(&a.route),
    )
}

async fn index(State(s): St) -> ApiResult<Html<String>> {
    let now = s.engine.clock.now();
    let active = db::active_alarms(&s.engine.db).await?;
    let mut body = String::from("<h1>Lockdown</h1>");
    if active.is_empty() {
        body.push_str("<p>All clear. No active alarms.</p>");
    }
    for a in &active {
        body.push_str(&alarm_card(a, now));
    }
    let recent: Vec<_> = db::recent_alarms(&s.engine.db, 20)
        .await?
        .into_iter()
        .filter(|a| !a.is_active())
        .collect();
    if !recent.is_empty() {
        body.push_str("<h2>Recent</h2>");
        for a in &recent {
            body.push_str(&format!(
                r#"<div><a href="/alarms/{}">{}</a> <span class="muted">{} · {}</span></div>"#,
                a.id,
                esc(&a.title),
                date_time(a.fired_at),
                a.level()
            ));
        }
    }
    Ok(page("Lockdown", &body))
}

async fn alarm_page(State(s): St, Path(id): Path<i64>) -> ApiResult<Html<String>> {
    let now = s.engine.clock.now();
    let a = db::alarm(&s.engine.db, id)
        .await?
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "no such alarm".into()))?;
    let people = db::people(&s.engine.db).await?;
    let name = |id: &Option<String>| {
        id.as_ref()
            .map(|i| {
                people
                    .iter()
                    .find(|p| &p.id == i)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| i.clone())
            })
            .unwrap_or_default()
    };
    let mut body = format!("<h1>{}</h1>{}", esc(&a.title), alarm_card(&a, now));
    body.push_str("<h2>Timeline</h2><ol>");
    for e in db::alarm_events(&s.engine.db, id).await? {
        let data: Value = e
            .data_json
            .as_deref()
            .and_then(|d| serde_json::from_str(d).ok())
            .unwrap_or_default();
        let who = name(&e.actor_person_id);
        let via = data["via"]
            .as_str()
            .map(|v| format!(" from {v}"))
            .unwrap_or_default();
        let what = match e.action.as_str() {
            "triggered" => "Triggered.".to_string(),
            "ack" => format!("<strong>{} acknowledged</strong>{via}.", esc(&who)),
            "unack" => format!(
                "Marked as triggered{}.",
                if who.is_empty() {
                    String::new()
                } else {
                    format!(" by {}", esc(&who))
                }
            ),
            "all_clear" => format!(
                "<strong>{}: All clear, {}.</strong>",
                esc(&who),
                esc(e.reason.as_deref().unwrap_or("Other"))
            ),
            "note" => format!(
                "<strong>{} added a note.</strong>",
                esc(if who.is_empty() { "Lockdown" } else { &who })
            ),
            "reopen" => format!("Reopened by {}.", esc(&who)),
            "escalate" => format!("{} escalated now.", esc(&who)),
            _ => esc(data["text"].as_str().unwrap_or(&e.action)),
        };
        let note = e
            .note
            .as_deref()
            .map(|n| format!(" “{}”", esc(n)))
            .unwrap_or_default();
        body.push_str(&format!(
            "<li><span class=\"muted\">{}</span> {what}{note}</li>",
            clock_time_seconds(e.at)
        ));
    }
    body.push_str("</ol>");
    Ok(page(&a.title, &body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_check() {
        let mut h = HeaderMap::new();
        assert!(!bearer_ok(&h, "abc"));
        h.insert(header::AUTHORIZATION, "Bearer abc".parse().unwrap());
        assert!(bearer_ok(&h, "abc"));
        assert!(!bearer_ok(&h, "abd"));
        assert!(!bearer_ok(&h, "abcd"));
    }
}
