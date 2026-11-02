# Roadmap

## Proposed repo layout
```
Cargo.toml                 # workspace
crates/protocol/           # shared types: agent <-> hub messages, levels, alarm states
crates/hub/                # lockdown-hub (axum, sqlx, rumqttc); templates/, migrations/
crates/agent/              # desktop agent (tray-icon/muda, Slint)
streamdeck/                # TypeScript Stream Deck plugin
homeassistant/             # example light automations/blueprints, hub-offline automation
deploy/docker-compose.yml  # hub service joining the existing network
docs/
```

## Phase 1: hub core (next)
- [ ] Workspace, Dockerfile (multi-stage, small static image), compose snippet joining the existing network, `/data` volume.
- [ ] SQLite schema and migrations (`hub.md`).
- [ ] Grafana webhook ingest, alarm state machine, reconciliation with active alerts (startup and every 30 s).
- [ ] Grafana API: create the ready-made chains as contact points and the ready-made routes (`routing.md`); read the policy tree; silences; annotations.
- [ ] Escalation engine with hub-side timers (P6), safety rules, Follow and settle, ack timeout, snooze.
- [ ] HA WebSocket: presence, Focus, calendars; iPhone pushes with Acknowledge / Ack with note; action events.
- [ ] MQTT: discovery entities, retained `lockdown/state`, last-will.
- [ ] `/metrics`, drill endpoint.
- **Done when:** user stories 1, 5, 6, 7, 8 (phone + lights parts), 9 and 12 work end to end against the real Grafana and HA, and the safety rules have tests.

## Phase 2: hub web page
- [ ] Sign-in, roles, sessions.
- [ ] Alarms (live), alarm detail and timeline, confirmation sheets for every action (`alarm-lifecycle.md`), history.
- [ ] Chain builder with live preview, save and sync, test, duplicate.
- [ ] People, devices and pairing codes, audit log, settings.
- **Done when:** every action in `alarm-lifecycle.md` works from the page with notes recorded, and a custom chain built in the page appears and works in Grafana's policy editor.

## Phase 3: desktop agent (macOS + Windows)
- [ ] Pairing, WebSocket, reconnect with growing gaps, sleep and wake handling.
- [ ] Toast, hazard popup, CODE RED takeover, frame and bar (Windows AppBar, macOS floating bar or pill), action sheets, tray list, settings.
- [ ] Presence reporting (idle, lock, mic/camera), sent only on change.
- [ ] Local socket for the Stream Deck.
- [ ] CI resource-budget check on macOS and Windows runners.
- **Done when:** all 12 user stories pass, including stories 2 and 3 (presence-driven), and the budget check is green.

## Phase 4: Stream Deck plugin
- [ ] Status key, per-alarm keys, offline state; actions go through agent sheets.

## Phase 5: Home Assistant pieces and hardening
- [ ] Example light automations and blueprints per level, with restore on resolve; hub-offline automation.
- [ ] Grafana "hub heartbeat missing" rule sent to email; optional dashboard on `/metrics`.
- [ ] Nightly backup, retention pruning, install docs.

## Open questions for Dylan
1. The **names of the Docker network and the Grafana, HA and Mosquitto containers**, and whether **Mosquitto requires a username and password**.
2. **How HA data reaches Grafana** (Prometheus, InfluxDB, something else), and whether a Prometheus-compatible scraper can read the hub's `/metrics` (needed for presence-based rules like "missed meeting").
3. **Grafana version**, which affects provisioning API details.
4. **Which calendar** holds work meetings, and whether it's already in HA.
5. Confirm the **Proposed** items in `decisions.md`, especially P6 (hub-side timers) and P7 (HA WebSocket API).

## Things to verify while building
- Grafana: the webhook payload (fingerprint, labels, status); whether the "managed by Lockdown" contact points can't be edited in the UI (provenance header); policy tree read/write via the provisioning API; silence create/expire; the smallest workable group wait and repeat interval.
- HA: critical-alert payload for iOS (`push.interruption-level: critical` and/or `sound.critical`), `behavior: textInput` actions, Focus sensor availability, `mobile_app_notification_action` event shape.
- Slint: transparent, click-through, always-on-top windows on both OSes; drawing over macOS full-screen Spaces.
- The idle memory and CPU of tray-icon + Slint against the budget.
