//! `POST /devices/token` swaps a pairing code for a computer's token, and
//! `GET /ws/agent` is each computer's one connection (clients.md).

use super::follow::send_snapshots;
use super::{AgentHub, Out};
use crate::db::{self, Device};
use crate::engine::{Actor, Engine};
use crate::web::AppState;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use lockdown_protocol::{AgentMessage, HubMessage, TokenRequest, TokenResponse};
use lockdown_protocol::{TOKEN_PATH, WS_PATH};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route(TOKEN_PATH, post(token))
        .route(WS_PATH, get(upgrade))
}

async fn token(State(s): State<Arc<AppState>>, Json(r): Json<TokenRequest>) -> Response {
    let now = s.engine.now();
    let Some(c) = s.agents.take_code(&r.code, &r.verifier, now) else {
        return (
            StatusCode::BAD_REQUEST,
            "unknown, used or expired code: press Sign in in the agent again",
        )
            .into_response();
    };
    let db = &s.engine.db;
    let (device_id, token) =
        match db::pair_device(db, c.person, &c.name, c.os.as_deref(), now).await {
            Ok(t) => t,
            Err(e) => {
                tracing::error!("pairing a computer failed: {e:#}");
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the hub couldn't save it",
                )
                    .into_response();
            }
        };
    s.agents.paired(&device_id, c.person);
    let change = json!({"paired": c.name, "os": c.os});
    let _ = db::audit(db, now, Some(c.person), "device", &device_id, &change).await;
    Json(TokenResponse { device_id, token }).into_response()
}

fn bearer(h: &HeaderMap) -> Option<String> {
    let v = h.get(header::AUTHORIZATION)?.to_str().ok()?;
    let t = v.strip_prefix("Bearer ").or(v.strip_prefix("bearer "))?;
    Some(t.trim().to_string())
}

/// The token is checked first, so a computer that isn't paired hears 401.
async fn upgrade(
    State(s): State<Arc<AppState>>,
    h: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let device = match bearer(&h) {
        Some(t) => db::device_by_token(&s.engine.db, &t).await.ok().flatten(),
        None => None,
    };
    let Some(device) = device else {
        return (StatusCode::UNAUTHORIZED, "this computer isn't paired").into_response();
    };
    let ws = match ws {
        Ok(ws) => ws,
        Err(e) => return e.into_response(),
    };
    let (engine, agents) = (s.engine.clone(), s.agents.clone());
    ws.on_upgrade(move |socket| run(engine, agents, device, socket))
}

/// Sends a ping this often; a connection silent for three times as long is dropped.
const PING: Duration = Duration::from_secs(30);

async fn run(engine: Arc<Engine>, agents: Arc<AgentHub>, d: Device, socket: WebSocket) {
    let (id, mut rx) = agents.attach(&d);
    tracing::info!("{} connected", d.name);
    let (mut sink, mut stream) = socket.split();
    agents.send(
        &d.id,
        HubMessage::Welcome {
            device_id: d.id.clone(),
            device_name: d.name.clone(),
            person_name: d.person_name.clone(),
        },
    );
    send_snapshots(&engine, &agents, Some(&d.id)).await;
    let mut ping = tokio::time::interval(PING);
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(Out::Msg(m)) => {
                    let text = serde_json::to_string(&m).unwrap_or_default();
                    if sink.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                Some(Out::Replaced) | None => {
                    let frame = CloseFrame { code: 4000, reason: "replaced".into() };
                    let _ = sink.send(Message::Close(Some(frame))).await;
                    break;
                }
            },
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(t))) => {
                    heard = Instant::now();
                    match serde_json::from_str::<AgentMessage>(&t) {
                        Ok(m) => handle(&engine, &agents, &d, m).await,
                        Err(e) => tracing::warn!("{} sent something unreadable: {e}", d.name),
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => heard = Instant::now(),
            },
            _ = ping.tick() => {
                if heard.elapsed() > PING * 3 {
                    tracing::warn!("{} went quiet; dropping the connection", d.name);
                    break;
                }
                agents.send(&d.id, HubMessage::Ping);
            }
        }
    }
    agents.detach(&d.id, id);
    let _ = db::device_seen(&engine.db, &d.id, engine.now()).await;
    tracing::info!("{} disconnected", d.name);
}

/// One message from a computer. Acks and resolves run in their own task:
/// they send closes and snapshots back down this same connection.
pub async fn handle(engine: &Arc<Engine>, agents: &AgentHub, d: &Device, m: AgentMessage) {
    let r = match m {
        AgentMessage::Hello {
            version,
            os,
            has_stream_deck,
        } => {
            db::device_hello(
                &engine.db,
                &d.id,
                &version,
                &os,
                has_stream_deck,
                engine.now(),
            )
            .await
        }
        AgentMessage::Presence { presence } => {
            agents.set_in_use(&d.id, presence.in_use);
            Ok(())
        }
        AgentMessage::Shown { delivery } => {
            agents.shown(delivery);
            Ok(())
        }
        AgentMessage::Ack { incident } => act(engine, d, incident, false),
        AgentMessage::Resolve { incident } => act(engine, d, incident, true),
        AgentMessage::Pong => Ok(()),
    };
    if let Err(e) = r {
        tracing::warn!("a message from {} failed: {e:#}", d.name);
    }
}

fn act(engine: &Arc<Engine>, d: &Device, n: i64, resolve: bool) -> anyhow::Result<()> {
    let (engine, person, name) = (engine.clone(), d.person_id, d.name.clone());
    tokio::spawn(async move {
        let r = async {
            let p = db::person(&engine.db, person).await?;
            let by = p.map(Actor::Person).unwrap_or(Actor::Source(name.clone()));
            match resolve {
                true => engine.resolve(&[n], &by, "").await,
                false => engine.acknowledge(&[n], &by, "").await,
            }
        };
        if let Err(e) = r.await {
            tracing::warn!("{name} couldn't change incident #{n}: {e:#}");
        }
    });
    Ok(())
}
