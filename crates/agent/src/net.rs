//! The one connection to the hub (`desktop-agent.md` § Talking to the hub).
//!
//! It runs on its own thread with a single-threaded tokio runtime and
//! waits on events: the hub pushes, the agent never polls. If the hub is
//! down it retries with growing gaps of up to 60 s.

use futures_util::{SinkExt, StreamExt};
use lockdown_protocol::{AgentMessage, HubMessage, WS_PATH};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};

/// The hub pings every 30 s; three missed pings mean the link is dead.
const SILENT: Duration = Duration::from_secs(90);
const MAX_GAP: Duration = Duration::from_secs(60);

pub enum Cmd {
    /// Connect to this hub with this token, or stop (`None`, signed out).
    Connect(Option<(String, String)>),
    Send(AgentMessage),
    /// The computer woke from sleep: reconnect now and catch up.
    Woke,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    NotSignedIn,
    Connecting,
    Online,
    Offline(String),
    /// The hub said 401: this computer was revoked or never linked.
    SignInAgain,
}

pub enum Event {
    Status(Status),
    Hub(HubMessage),
}

pub type Tx = mpsc::UnboundedSender<Cmd>;

pub fn spawn(has_deck: Arc<AtomicUsize>, emit: impl Fn(Event) + Send + 'static) -> Tx {
    let (tx, rx) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("hub".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            rt.block_on(run(rx, has_deck, emit));
        })
        .expect("hub thread");
    tx
}

/// What ended a connection.
enum End {
    Lost(String),
    /// Close code 4000: replaced by another connection, or revoked.
    Replaced,
    Reconfigured,
    Woke,
    Quit,
}

#[derive(Default)]
struct Sticky {
    /// The latest presence and alarms showing, resent after reconnecting
    /// (the hub starts every connection at "online, not in use").
    presence: Option<AgentMessage>,
    showing: Option<AgentMessage>,
}

async fn run(
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    has_deck: Arc<AtomicUsize>,
    emit: impl Fn(Event),
) {
    let mut target: Option<(String, String)> = None;
    let mut sticky = Sticky::default();
    let mut gap = Duration::from_secs(1);
    loop {
        let Some((hub, token)) = target.clone() else {
            emit(Event::Status(Status::NotSignedIn));
            match wait(&mut rx, &mut sticky, None).await {
                Some(Cmd::Connect(t)) => target = t,
                None => return,
                _ => {}
            }
            continue;
        };
        emit(Event::Status(Status::Connecting));
        let end = match connect(&hub, &token).await {
            Ok(ws) => {
                gap = Duration::from_secs(1);
                emit(Event::Status(Status::Online));
                session(ws, &mut rx, &mut sticky, &has_deck, &emit).await
            }
            // Never linked, or revoked (seen as close 4000, then this).
            Err(Fail::Unauthorized) => {
                emit(Event::Status(Status::SignInAgain));
                match wait(&mut rx, &mut sticky, None).await {
                    Some(Cmd::Connect(t)) => target = t,
                    None => return,
                    _ => {}
                }
                continue;
            }
            Err(Fail::Other(e)) => End::Lost(e),
        };
        match end {
            End::Replaced => {
                // Reconnect once; a 401 then means revoked. The short pause
                // stops two copies of one token from trading places forever.
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            End::Woke | End::Reconfigured => {
                gap = Duration::from_secs(1);
                continue;
            }
            End::Quit => return,
            End::Lost(why) => {
                tracing::info!("hub connection: {why}; retrying in {}s", gap.as_secs());
                emit(Event::Status(Status::Offline(why)));
                match wait(&mut rx, &mut sticky, Some(gap)).await {
                    Some(Cmd::Connect(t)) => {
                        target = t;
                        gap = Duration::from_secs(1);
                    }
                    Some(Cmd::Woke) => gap = Duration::from_secs(1),
                    None => return,
                    _ => gap = (gap * 2).min(MAX_GAP),
                }
            }
        }
    }
}

/// Waits for a command that changes what to do, keeping `Send`s for later.
/// With a timeout, returns `Some(Cmd::Send(Pong))` when it runs out.
async fn wait(
    rx: &mut mpsc::UnboundedReceiver<Cmd>,
    sticky: &mut Sticky,
    timeout: Option<Duration>,
) -> Option<Cmd> {
    let sleep = tokio::time::sleep(timeout.unwrap_or(Duration::from_secs(86_400 * 365)));
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            c = rx.recv() => match c? {
                Cmd::Send(m) => keep(sticky, &m),
                other => return Some(other),
            },
            _ = &mut sleep, if timeout.is_some() => return Some(Cmd::Send(AgentMessage::Pong)),
        }
    }
}

fn keep(sticky: &mut Sticky, m: &AgentMessage) {
    match m {
        AgentMessage::Presence { .. } => sticky.presence = Some(m.clone()),
        AgentMessage::Showing { .. } => sticky.showing = Some(m.clone()),
        // An ack can't wait: the agent only offers it while online.
        _ => {}
    }
}

enum Fail {
    Unauthorized,
    Other(String),
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// `http://hub:8080` → `ws://hub:8080/ws/agent`.
pub fn ws_url(hub: &str) -> String {
    let hub = hub.trim_end_matches('/');
    let rest = hub
        .strip_prefix("https://")
        .map(|r| format!("wss://{r}"))
        .or_else(|| hub.strip_prefix("http://").map(|r| format!("ws://{r}")))
        .unwrap_or_else(|| format!("ws://{hub}"));
    format!("{rest}{WS_PATH}")
}

async fn connect(hub: &str, token: &str) -> Result<Ws, Fail> {
    let mut req = ws_url(hub)
        .into_client_request()
        .map_err(|e| Fail::Other(e.to_string()))?;
    let auth = format!("Bearer {token}")
        .parse()
        .map_err(|_| Fail::Unauthorized)?;
    req.headers_mut().insert("authorization", auth);
    let fut = tokio_tungstenite::connect_async(req);
    match tokio::time::timeout(Duration::from_secs(15), fut).await {
        Err(_) => Err(Fail::Other("timed out".into())),
        Ok(Ok((ws, _))) => Ok(ws),
        Ok(Err(tungstenite::Error::Http(r))) if r.status() == 401 => Err(Fail::Unauthorized),
        Ok(Err(e)) => Err(Fail::Other(e.to_string())),
    }
}

async fn session(
    ws: Ws,
    rx: &mut mpsc::UnboundedReceiver<Cmd>,
    sticky: &mut Sticky,
    has_deck: &AtomicUsize,
    emit: &impl Fn(Event),
) -> End {
    let (mut out, mut inc) = ws.split();
    let mut first = vec![AgentMessage::Hello {
        version: env!("CARGO_PKG_VERSION").into(),
        os: crate::platform::OS.into(),
        has_stream_deck: has_deck.load(Ordering::Relaxed) > 0,
    }];
    first.extend(sticky.presence.clone());
    first.extend(sticky.showing.clone());
    for m in first {
        if let Err(e) = send(&mut out, &m).await {
            return End::Lost(e);
        }
    }
    loop {
        let m = tokio::select! {
            m = tokio::time::timeout(SILENT, inc.next()) => m,
            c = rx.recv() => {
                match c {
                    None => return End::Quit,
                    Some(Cmd::Connect(_)) => return End::Reconfigured,
                    Some(Cmd::Woke) => return End::Woke,
                    Some(Cmd::Send(m)) => {
                        keep(sticky, &m);
                        if let Err(e) = send(&mut out, &m).await {
                            return End::Lost(e);
                        }
                    }
                }
                continue;
            }
        };
        let m = match m {
            Err(_) => return End::Lost("the hub went quiet".into()),
            Ok(None) => return End::Lost("the hub closed the connection".into()),
            Ok(Some(Err(e))) => return End::Lost(e.to_string()),
            Ok(Some(Ok(m))) => m,
        };
        match m {
            Message::Text(t) => match serde_json::from_str::<HubMessage>(&t) {
                Ok(HubMessage::Ping) => {
                    if let Err(e) = send(&mut out, &AgentMessage::Pong).await {
                        return End::Lost(e);
                    }
                }
                Ok(m) => emit(Event::Hub(m)),
                Err(e) => tracing::debug!("unknown message from the hub: {e}"),
            },
            Message::Close(Some(f)) if u16::from(f.code) == 4000 => return End::Replaced,
            Message::Close(_) => return End::Lost("the hub closed the connection".into()),
            _ => {}
        }
    }
}

async fn send<S>(out: &mut S, m: &AgentMessage) -> Result<(), String>
where
    S: futures_util::Sink<Message, Error = tungstenite::Error> + Unpin,
{
    let t = serde_json::to_string(m).map_err(|e| e.to_string())?;
    out.send(Message::Text(t)).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn hub_addresses_become_websocket_urls() {
        assert_eq!(
            super::ws_url("http://hub.lan:8080/"),
            "ws://hub.lan:8080/ws/agent"
        );
        assert_eq!(
            super::ws_url("https://hub.ts.net"),
            "wss://hub.ts.net/ws/agent"
        );
    }
}
