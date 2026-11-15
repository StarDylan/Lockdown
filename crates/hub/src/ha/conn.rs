//! The WebSocket connection to Home Assistant, kept open with growing
//! gaps between reconnects.

use super::people::{apply_state, import_people, on_action};
use super::*;

/// Something Home Assistant said that the engine has to hear about.
enum Work {
    /// Every state, on connect: import people, then read presence.
    States(Vec<Value>),
    /// One entity changed: (entity, state).
    State(String, String),
    /// A button on a push was pressed.
    Action(Value),
}

impl Work {
    async fn run(self, engine: &Engine) -> Result<()> {
        match self {
            Work::States(states) => {
                if let Err(e) = import_people(engine, &states).await {
                    tracing::warn!("importing people: {e:#}");
                }
                for s in &states {
                    if let (Some(e), Some(st)) = (s["entity_id"].as_str(), s["state"].as_str()) {
                        apply_state(engine, e, st).await?;
                    }
                }
                Ok(())
            }
            Work::State(entity, state) => apply_state(engine, &entity, &state).await,
            Work::Action(data) => on_action(engine, &data).await,
        }
    }
}

impl HaConnection {
    /// Keeps a connection open forever, reconnecting with growing gaps.
    pub async fn run(mut self, engine: Arc<Engine>) {
        let mut backoff = Duration::from_secs(1);
        loop {
            match self.session(&engine).await {
                Ok(()) => backoff = Duration::from_secs(1),
                Err(e) => tracing::warn!("Home Assistant connection: {e:#}"),
            }
            self.cache.connected.store(false, Ordering::SeqCst);
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(60));
        }
    }

    async fn session(&mut self, engine: &Arc<Engine>) -> Result<()> {
        let (ws, _) = tokio_tungstenite::connect_async(&self.ws_url)
            .await
            .with_context(|| format!("connecting to {}", self.ws_url))?;
        let (mut sink, mut stream) = ws.split();

        // Auth handshake.
        let mut authed = false;
        while let Some(msg) = stream.next().await {
            let Message::Text(t) = msg? else { continue };
            let v: Value = serde_json::from_str(&t)?;
            match v["type"].as_str() {
                Some("auth_required") => {
                    sink.send(Message::Text(
                        json!({ "type": "auth", "access_token": self.token }).to_string(),
                    ))
                    .await?;
                }
                Some("auth_ok") => {
                    authed = true;
                    break;
                }
                Some("auth_invalid") => {
                    bail!("Home Assistant rejected the token: {}", v["message"])
                }
                _ => {}
            }
        }
        if !authed {
            bail!("connection closed during auth");
        }
        tracing::info!("connected to Home Assistant");
        self.cache.connected.store(true, Ordering::SeqCst);

        // Engine work runs on its own task, in order, so this loop keeps
        // reading: the engine may be waiting for a call's answer while it
        // holds its lock, and presence and Ack buttons need that lock.
        let (work, mut todo) = mpsc::unbounded_channel::<Work>();
        {
            let engine = engine.clone();
            tokio::spawn(async move {
                while let Some(w) = todo.recv().await {
                    if let Err(e) = w.run(&engine).await {
                        tracing::warn!("Home Assistant event: {e:#}");
                    }
                }
            });
        }

        let mut next_id: u64 = 1;
        let mut pending: HashMap<u64, &'static str> = HashMap::new();
        // Calls someone is waiting on: Home Assistant's answer goes back.
        let mut replies: HashMap<u64, oneshot::Sender<Result<()>>> = HashMap::new();
        let mut send =
            |v: Value, purpose: &'static str, pending: &mut HashMap<u64, &'static str>| {
                let mut v = v;
                v["id"] = json!(next_id);
                pending.insert(next_id, purpose);
                next_id += 1;
                Message::Text(v.to_string())
            };
        for (cmd, purpose) in [
            (json!({ "type": "get_states" }), "states"),
            (json!({ "type": "get_services" }), "services"),
            (
                json!({ "type": "subscribe_events", "event_type": "state_changed" }),
                "subscribe",
            ),
            (
                json!({ "type": "subscribe_events", "event_type": "mobile_app_notification_action" }),
                "subscribe",
            ),
        ] {
            sink.send(send(cmd, purpose, &mut pending)).await?;
        }

        let mut ping = tokio::time::interval(Duration::from_secs(30));
        loop {
            tokio::select! {
                out = self.rx.recv() => {
                    let Some((cmd, reply)) = out else { return Ok(()) };
                    let msg = send(cmd, "call", &mut pending);
                    if let Some(reply) = reply {
                        // The id this call just took.
                        if let Some(id) = pending.keys().max().copied() {
                            replies.insert(id, reply);
                        }
                    }
                    sink.send(msg).await?;
                }
                _ = ping.tick() => {
                    sink.send(send(json!({ "type": "ping" }), "ping", &mut pending)).await?;
                }
                msg = stream.next() => {
                    let Some(msg) = msg else { bail!("Home Assistant closed the connection") };
                    let t = match msg? {
                        Message::Text(t) => t,
                        Message::Close(_) => bail!("Home Assistant closed the connection"),
                        _ => continue,
                    };
                    let v: Value = serde_json::from_str(&t)?;
                    match v["type"].as_str() {
                        Some("result") => {
                            let id = v["id"].as_u64().unwrap_or(0);
                            let purpose = pending.remove(&id).unwrap_or("?");
                            if let Some(reply) = replies.remove(&id) {
                                let _ = reply.send(call_result(&v));
                                continue;
                            }
                            if v["success"] != json!(true) {
                                tracing::warn!(purpose, "Home Assistant call failed: {}", v["error"]);
                                continue;
                            }
                            match purpose {
                                "services" => {
                                    let mut names: Vec<String> = v["result"]["notify"].as_object()
                                        .map(|m| m.keys().cloned().collect()).unwrap_or_default();
                                    names.sort();
                                    *self.cache.notify_services.write().unwrap() = names;
                                }
                                "states" => {
                                    let states = v["result"].as_array().cloned().unwrap_or_default();
                                    for st in &states {
                                        self.cache.set(st);
                                    }
                                    let _ = work.send(Work::States(states));
                                }
                                _ => {}
                            }
                        }
                        Some("pong") => { pending.remove(&v["id"].as_u64().unwrap_or(0)); }
                        Some("event") => {
                            let ev = &v["event"];
                            match ev["event_type"].as_str() {
                                Some("state_changed") => {
                                    let entity = ev["data"]["entity_id"].as_str().unwrap_or_default();
                                    let new = &ev["data"]["new_state"];
                                    if new.is_null() { self.cache.remove(entity); } else { self.cache.set(new); }
                                    let state = new["state"].as_str().unwrap_or("unknown");
                                    let _ = work.send(Work::State(entity.to_string(), state.to_string()));
                                }
                                Some("mobile_app_notification_action") => {
                                    let _ = work.send(Work::Action(ev["data"].clone()));
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
