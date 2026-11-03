//! `GET /ws/agent`: one WebSocket per desktop computer (Phase 3).
//!
//! The hub pushes; the agent never polls. On connect the agent gets a
//! Welcome and the alarm list; after that a new list only when it
//! changes, alerts as the engine sends them, and a ping every 30 s. A
//! computer silent for 90 s is dropped and counts as offline.

use super::St;
use crate::db::{self, DeviceRow};
use crate::web::AppState;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use lockdown_protocol::{AgentMessage, AgentPresence, HubMessage};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;

const PING: Duration = Duration::from_secs(30);
const SILENT: Duration = Duration::from_secs(90);

pub async fn ws(State(s): St, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let device = match token {
        Some(t) => db::device_by_token(&s.engine.db, t).await.ok().flatten(),
        None => None,
    };
    let Some(device) = device else {
        // The agent shows "Sign in again" on 401.
        return (StatusCode::UNAUTHORIZED, "unknown computer").into_response();
    };
    upgrade.on_upgrade(move |socket| async move {
        let id = device.id.clone();
        if let Err(e) = run(s, device, socket).await {
            tracing::debug!(device = id, "agent connection: {e:#}");
        }
    })
}

async fn send(
    sock: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    m: &HubMessage,
) -> anyhow::Result<()> {
    sock.send(Message::Text(serde_json::to_string(m)?.into()))
        .await?;
    Ok(())
}

async fn run(s: Arc<AppState>, device: DeviceRow, socket: WebSocket) -> anyhow::Result<()> {
    let engine = &s.engine;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let conn = engine.agents.connect(&device.id, tx);
    tracing::info!(device = device.id, "computer connected");
    // Connecting counts as online-not-in-use until the agent says otherwise.
    engine
        .agent_presence(&device.id, conn, Some(AgentPresence::default()))
        .await?;

    let r = serve(&s, &device, socket, &mut rx).await;

    engine.agent_presence(&device.id, conn, None).await?;
    db::device_seen(&engine.db, &device.id, engine.clock.now()).await?;
    tracing::info!(device = device.id, "computer disconnected");
    r
}

async fn serve(
    s: &AppState,
    device: &DeviceRow,
    socket: WebSocket,
    rx: &mut mpsc::UnboundedReceiver<HubMessage>,
) -> anyhow::Result<()> {
    let engine = &s.engine;
    let (mut out, mut inc) = socket.split();
    let person = db::person(&engine.db, &device.person_id).await?;
    send(
        &mut out,
        &HubMessage::Welcome {
            device_id: device.id.clone(),
            device_name: device.name.clone(),
            person_name: person.map(|p| p.name).unwrap_or_default(),
        },
    )
    .await?;
    let mut last = engine.agent_alarms(&device.person_id).await?;
    send(
        &mut out,
        &HubMessage::Snapshot {
            alarms: last.clone(),
        },
    )
    .await?;

    let mut changed = engine.changed.subscribe();
    let mut ping = tokio::time::interval_at(Instant::now() + PING, PING);
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            m = rx.recv() => match m {
                Some(m) => send(&mut out, &m).await?,
                // Replaced by a newer connection, or revoked: the agent
                // reconnects, and a revoked one then gets 401.
                None => {
                    let bye = CloseFrame { code: 4000, reason: "replaced or revoked".into() };
                    let _ = out.send(Message::Close(Some(bye))).await;
                    return Ok(());
                }
            },
            r = changed.changed() => {
                r?;
                let now = engine.agent_alarms(&device.person_id).await?;
                if now != last {
                    send(&mut out, &HubMessage::Snapshot { alarms: now.clone() }).await?;
                    last = now;
                }
            }
            _ = ping.tick() => {
                if heard.elapsed() > SILENT {
                    anyhow::bail!("silent for {}s", heard.elapsed().as_secs());
                }
                send(&mut out, &HubMessage::Ping).await?;
            }
            m = inc.next() => {
                let Some(m) = m else { return Ok(()) };
                heard = Instant::now();
                match m? {
                    Message::Text(t) => match serde_json::from_str::<AgentMessage>(&t) {
                        Ok(m) => handle(s, device, m).await,
                        Err(e) => tracing::debug!(device = device.id, "bad message: {e}"),
                    },
                    Message::Close(_) => return Ok(()),
                    _ => {}
                }
            }
        }
    }
}

async fn handle(s: &AppState, device: &DeviceRow, m: AgentMessage) {
    let engine = &s.engine;
    let r = match m {
        AgentMessage::Hello {
            version,
            os,
            has_stream_deck,
        } => {
            db::device_hello(
                &engine.db,
                &device.id,
                &version,
                &os,
                has_stream_deck,
                engine.clock.now(),
            )
            .await
        }
        AgentMessage::Presence { presence } => {
            // `conn` only matters for going offline.
            engine.agent_presence(&device.id, 0, Some(presence)).await
        }
        AgentMessage::Showing { alarm_ids } => {
            engine.agents.set_showing(&device.id, alarm_ids);
            Ok(())
        }
        AgentMessage::Ack { alarm_id, note } => engine.agent_ack(device, alarm_id, note).await,
        AgentMessage::Pong => Ok(()),
    };
    if let Err(e) = r {
        tracing::warn!(device = device.id, "agent message: {e:#}");
    }
}
