//! `POST /api/v2/ha/connect` swaps the hub page's one-time connection token
//! for a long-lived one, and `GET /api/v2/ha/ws` is the connection itself
//! (homeassistant.md, "Setup" and "Connection").

use super::proto::{In, Out};
use super::{act, follow, HaHub};
use crate::db;
use crate::engine::Engine;
use crate::web::AppState;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/v2/ha/connect", post(connect))
        .route("/api/v2/ha/ws", get(upgrade))
}

#[derive(Deserialize)]
struct ConnectBody {
    #[serde(default)]
    token: String,
}

fn refuse(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({"ok": false, "error": error}))).into_response()
}

async fn connect(State(s): State<Arc<AppState>>, body: Option<Json<ConnectBody>>) -> Response {
    let token = body.map(|b| b.0.token).unwrap_or_default();
    match db::redeem_setup_token(&s.engine.db, &token, s.engine.now()).await {
        Ok(Some(long)) => {
            // A new link replaces the old one, connection and all.
            s.ha.drop_connection();
            Json(json!({"ok": true, "token": long, "hub": env!("CARGO_PKG_VERSION")}))
                .into_response()
        }
        Ok(None) => refuse(
            StatusCode::UNAUTHORIZED,
            "that connection token is wrong, used or more than an hour old: make a new one on the hub's Integrations page",
        ),
        Err(e) => {
            tracing::error!("home assistant connect failed: {e:#}");
            refuse(StatusCode::INTERNAL_SERVER_ERROR, "the hub couldn't save the link")
        }
    }
}

fn bearer(h: &HeaderMap) -> Option<String> {
    let v = h.get(header::AUTHORIZATION)?.to_str().ok()?;
    let t = v.strip_prefix("Bearer ").or(v.strip_prefix("bearer "))?;
    Some(t.trim().to_string())
}

async fn upgrade(State(s): State<Arc<AppState>>, h: HeaderMap, ws: WebSocketUpgrade) -> Response {
    let ok = match bearer(&h) {
        Some(t) => db::ha_token_ok(&s.engine.db, &t).await.unwrap_or(false),
        None => false,
    };
    if !ok {
        return refuse(
            StatusCode::UNAUTHORIZED,
            "Home Assistant isn't connected to this hub: set the Lockdown integration up again",
        );
    }
    let (engine, ha) = (s.engine.clone(), s.ha.clone());
    ws.on_upgrade(move |socket| run(engine, ha, socket))
}

/// Sends a ping this often; a connection silent for three times as long is dropped.
const PING: Duration = Duration::from_secs(30);

async fn run(engine: Arc<Engine>, ha: Arc<HaHub>, socket: WebSocket) {
    let (id, mut rx) = ha.attach();
    tracing::info!("home assistant connected");
    let (mut sink, mut stream) = socket.split();
    if let Ok(snap) = follow::snapshot(&engine).await {
        ha.send(Out::Snapshot(snap));
    }
    if let Err(e) = ha.refresh_watch().await {
        tracing::warn!("home assistant: watch list failed: {e:#}");
    }
    let mut ping = tokio::time::interval(PING);
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            out = rx.recv() => {
                let Some(out) = out else { break };
                let text = serde_json::to_string(&out).unwrap_or_default();
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(t))) => {
                    heard = Instant::now();
                    match serde_json::from_str::<In>(&t) {
                        Ok(m) => handle(&engine, &ha, m).await,
                        Err(e) => tracing::warn!("home assistant sent something unreadable: {e}"),
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => heard = Instant::now(),
            },
            _ = ping.tick() => {
                if heard.elapsed() > PING * 3 {
                    tracing::warn!("home assistant went quiet; dropping the connection");
                    break;
                }
                ha.send(Out::Ping);
            }
        }
    }
    ha.detach(id);
    let _ = db::ha_gone(&engine.db, engine.now()).await;
    tracing::info!("home assistant disconnected");
}

/// One message from HA. Actions run in their own task, because they can
/// wait on calls whose results arrive on this same connection.
pub async fn handle(engine: &Arc<Engine>, ha: &Arc<HaHub>, m: In) {
    let db = &engine.db;
    let r = match m {
        In::Hello {
            ha_version,
            version,
        } => db::ha_hello(db, engine.now(), &ha_version, &version).await,
        In::Catalog(c) => db::save_catalog(db, &c).await,
        In::States { states } => {
            ha.set_states(states);
            Ok(())
        }
        In::CallResult { id, ok, error } => {
            let r = if ok {
                Ok(())
            } else {
                Err(error.unwrap_or_else(|| "it failed".into()))
            };
            ha.finish_call(id, r);
            Ok(())
        }
        In::Action { id, data } => {
            let (engine, ha) = (engine.clone(), ha.clone());
            tokio::spawn(async move {
                let out = match act::action(&engine, &data).await {
                    Ok(answer) => Out::ActionResult {
                        id,
                        ok: true,
                        answer,
                        error: None,
                    },
                    Err(e) => Out::ActionResult {
                        id,
                        ok: false,
                        answer: serde_json::Value::Null,
                        error: Some(e),
                    },
                };
                ha.send(out);
            });
            Ok(())
        }
        In::PushAction { action, device } => {
            let engine = engine.clone();
            tokio::spawn(async move {
                if let Err(e) = act::push_action(&engine, &action, device.as_deref()).await {
                    tracing::warn!("home assistant push action {action} failed: {e:#}");
                }
            });
            Ok(())
        }
        In::Ping => {
            ha.send(Out::Pong);
            Ok(())
        }
        In::Pong => Ok(()),
    };
    if let Err(e) = r {
        tracing::warn!("home assistant message failed: {e:#}");
    }
}
