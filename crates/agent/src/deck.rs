//! The local socket for the Stream Deck plugin (D30, D35). The plugin
//! talks only to this agent, never to the hub: a WebSocket on 127.0.0.1
//! with a random port and key, written to a file only this user can read.

use crate::settings::{config_dir, write_private};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use lockdown_protocol::{DeckCommand, DeckFile, DeckMessage, DECK_FILE};
use rand::RngCore;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::Message;

pub struct Deck {
    status: watch::Sender<DeckMessage>,
    clients: Arc<AtomicUsize>,
}

impl Deck {
    /// Sends the status to every plugin, if it changed.
    pub fn publish(&self, m: DeckMessage) {
        self.status.send_if_modified(|old| {
            let changed = *old != m;
            *old = m;
            changed
        });
    }

    /// How many plugins are connected (the hub's Hello says whether a
    /// Stream Deck is in use).
    pub fn clients(&self) -> Arc<AtomicUsize> {
        self.clients.clone()
    }
}

/// Whether `/?key=…` in the request matches.
pub fn key_ok(uri: &str, key: &str) -> bool {
    url::Url::parse(&format!("ws://127.0.0.1{uri}"))
        .ok()
        .is_some_and(|u| u.query_pairs().any(|(k, v)| k == "key" && v == key))
}

pub fn start(on_cmd: impl Fn(DeckCommand) + Send + Sync + 'static) -> Deck {
    let (tx, rx) = watch::channel(DeckMessage::Status {
        online: false,
        alarms: vec![],
        sheet_for: None,
    });
    let clients = Arc::new(AtomicUsize::new(0));
    let deck = Deck {
        status: tx,
        clients: clients.clone(),
    };
    let on_cmd = Arc::new(on_cmd);
    std::thread::Builder::new()
        .name("streamdeck".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime");
            if let Err(e) = rt.block_on(serve(rx, clients, on_cmd)) {
                tracing::warn!("Stream Deck socket: {e:#}");
            }
        })
        .expect("streamdeck thread");
    deck
}

async fn serve(
    rx: watch::Receiver<DeckMessage>,
    clients: Arc<AtomicUsize>,
    on_cmd: Arc<dyn Fn(DeckCommand) + Send + Sync>,
) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let mut key = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut key);
    let key = URL_SAFE_NO_PAD.encode(key);
    let file = DeckFile {
        port: listener.local_addr()?.port(),
        key: key.clone(),
    };
    write_private(&config_dir().join(DECK_FILE), &serde_json::to_vec(&file)?)?;
    loop {
        let (stream, _) = listener.accept().await?;
        let (rx, clients, on_cmd, key) = (rx.clone(), clients.clone(), on_cmd.clone(), key.clone());
        tokio::spawn(async move {
            // The signature is tungstenite's.
            #[allow(clippy::result_large_err)]
            let check = |req: &Request, res: Response| -> Result<Response, ErrorResponse> {
                if key_ok(&req.uri().to_string(), &key) {
                    Ok(res)
                } else {
                    let mut e = ErrorResponse::new(Some("wrong key".into()));
                    *e.status_mut() = StatusCode::UNAUTHORIZED;
                    Err(e)
                }
            };
            let Ok(ws) = tokio_tungstenite::accept_hdr_async(stream, check).await else {
                return;
            };
            clients.fetch_add(1, Ordering::Relaxed);
            client(ws, rx, &*on_cmd).await;
            clients.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

async fn client(
    ws: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    mut rx: watch::Receiver<DeckMessage>,
    on_cmd: &(dyn Fn(DeckCommand) + Send + Sync),
) {
    let (mut out, mut inc) = ws.split();
    loop {
        let now = rx.borrow_and_update().clone();
        let Ok(t) = serde_json::to_string(&now) else {
            return;
        };
        if out.send(Message::Text(t)).await.is_err() {
            return;
        }
        loop {
            tokio::select! {
                r = rx.changed() => {
                    if r.is_err() { return; }
                    break;
                }
                m = inc.next() => match m {
                    Some(Ok(Message::Text(t))) => match serde_json::from_str::<DeckCommand>(&t) {
                        Ok(c) => on_cmd(c),
                        Err(e) => tracing::debug!("unknown Stream Deck message: {e}"),
                    },
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                    Some(Ok(_)) => {}
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_right_key_connects() {
        assert!(super::key_ok("/?key=abc", "abc"));
        assert!(!super::key_ok("/?key=abd", "abc"));
        assert!(!super::key_ok("/", "abc"));
    }
}
