# Architecture

Lockdown is a small, self-hosted incident system in the style of PagerDuty. Anything can send it alerts. It groups them into incidents, decides who to tell and how, and keeps the history. Grafana, Home Assistant and scripts are sources. Home Assistant, the desktop agents and (through the agents) the Stream Deck are where people get told.

## Components

| Component | Tech | Runs on | Job |
|---|---|---|---|
| **lockdown-hub** | Rust: axum, tokio, sqlx (SQLite), askama + htmx + SSE | Docker host | Services, integrations, trigger API, incidents, escalation, notification rules, the web UI, history |
| **Home Assistant integration** (`custom_components/lockdown`) | Python (HA requires it), installed with HACS | Inside Home Assistant | Relays notifications to HA notify services and scripts, `lockdown.*` actions, Lockdown entities, presence (V9) |
| **Desktop agent** | Native Rust (tray-icon/muda, Slint) | Dylan's Mac, the household's Windows PC | A contact method: banner, popup or CODE RED takeover (V7); tray list; "at a computer" signal; local socket for the Stream Deck |
| **Stream Deck plugin** | TypeScript (Elgato SDK) | Any computer with a Stream Deck | Status key. Talks only to the local agent |
| Grafana (existing) | — | Docker host | Just a source: alert rules send to Lockdown through Grafana's built-in PagerDuty contact point (V3, V4) |

v1's MQTT (Mosquitto), Grafana API token, Grafana policy sync and HA blueprints are gone (V3, V10).

## Data flow

```
 Grafana ── PagerDuty contact point ──▶ POST /v2/enqueue ─┐
 scripts, Uptime Kuma… ── curl ───────▶ POST /api/v2/alerts ─┤
 HA automations ── lockdown.trigger ──▶ HA integration ──────┤ (WebSocket, outbound from HA)
                                                             ▼
                                                      lockdown-hub ── SQLite /data/lockdown.db
                                     ┌───────────────────┼───────────────────┐
                    notify / script calls          agent WebSocket         web UI (SSE)
                                     ▼                   ▼                   ▼
                  HA integration → notify.mobile_app_*   Mac / Windows agent   browsers
                                   script.*              └─ localhost → Stream Deck
```

### The life of one alert
1. A source sends an event to an **integration** (it has a key, and it belongs to a **service**).
2. The hub finds the open alert with the same **dedup key** on that service, or creates one. A new alert joins an open incident on the service if it's inside the service's grouping window. Otherwise it opens a new **incident** (`model.md`).
3. The incident's urgency (Emergency, Urgent or Can wait) comes from the event, its severity (one fixed mapping), or the service default.
4. After the service's trigger delay, the hub assigns layer 1 of the service's **escalation policy**. Each assignee's **notification rules** for that urgency start (`notifications.md`).
5. Durable timers in SQLite run later rules, escalation, ack timeouts, snoozes and auto-resolve.
6. The first acknowledgement stops escalation and everyone's rules. The incident resolves when someone resolves it, when all its alerts resolve, or when it auto-resolves. Phone notifications are cleared by tag and desktops close their alerts.

## Who owns what

| Owner | Owns |
|---|---|
| Lockdown hub (web UI) | People, services, integrations and keys, escalation policies, contact methods, notification rules, presence entity choices, maintenance windows, incidents and history |
| Grafana | Its own alert rules, and which contact point they use |
| Home Assistant | Sensors and presence (the hub reads them through the integration), and what its scripts do (lights and so on) |

Everything a person sets up happens in a GUI: the hub's pages, HA's integration setup dialog, or Grafana's contact point form. The compose file holds only connection details and secrets.

## Network and security
- The hub publishes one port, bound to the LAN and the tailnet. Nothing faces the internet.
- Web sign-in is OIDC (D46). Members of `lockdown-admin` are admins (D49).
- **Integration keys** authenticate sources. They're stored hashed and shown in full only once (V20).
- The **HA integration** connects to the hub, not the other way round, with a connection token made on the hub page (V19). No HA token is needed in compose.
- Desktop agents sign in with OIDC and then hold a device token (D47).
- The agent ↔ Stream Deck socket is localhost-only, with a key file only the user can read.

## Environment (compose)

| Variable | Meaning |
|---|---|
| `TZ` | Time zone for the 12-hour times shown |
| `LOCKDOWN_LISTEN` | Default `0.0.0.0:8080` |
| `LOCKDOWN_DATA` | Default `/data` (the SQLite database and `backups/`) |
| `LOCKDOWN_PUBLIC_URL` | How browsers, phones and sources reach the hub, used in links and examples |
| `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET` | Sign-in |
| `LOCKDOWN_ADMIN_GROUP`, `OIDC_GROUPS_CLAIM` | Optional; default `lockdown-admin` and `groups` |
| `LOCKDOWN_HEARTBEAT_URL` | Optional; where the hourly health check reports, e.g. a Cronitor telemetry URL (V60) |

## Hub internals

```
crates/hub/src/
  main.rs            config from env, open DB, start engine and web server
  time.rs            Clock trait (FakeClock in tests), 12-hour formatting
  db/                one module per table group; migrations in crates/hub/migrations
  engine/            ingest (events → alerts → incidents), lifecycle actions, timers, notification dispatch
  api/               trigger API (native and Events v2), and the scripts API (api/scripts)
  ha/                the Home Assistant integration's WebSocket, sender and presence
  agents/            desktop agents: pairing, their WebSocket and deliveries
  outside.rs         sends each delivery to HA or an agent, and reads presence from both
  backup/            nightly backups (V40)
  health/            the hourly health check to LOCKDOWN_HEARTBEAT_URL (V60)
  metrics.rs         /metrics (V41)
  web/               pages, sign-in, SSE, API tokens
```

The engine is the only writer of incident state. Web handlers, the API and the timer loop all call it, and it broadcasts a change event the SSE stream and agent connections listen to. Engine tests drive it with a hand-moved clock and fake senders.
