# Roadmap

## Repo layout
```
Cargo.toml                 # workspace
crates/protocol/           # shared types: agent <-> hub messages, levels, alarm states
crates/hub/                # lockdown-hub (axum, sqlx, rumqttc); migrations/, Dockerfile
crates/agent/              # desktop agent (tray-icon/muda, Slint), Phase 3
streamdeck/                # TypeScript Stream Deck plugin, Phase 4
homeassistant/             # example light automations, hub-offline automation
compose.sample.yml         # sample compose service (D38)
.woodpecker/hub.yaml       # CI: test, build and push the hub image (D39)
docs/                      # all docs (D37)
```

## Phase 1: hub core (in progress)
- [x] Workspace, Dockerfile (multi-stage, static musl on distroless, about 15 MB), sample compose service, `/data` volume.
- [x] Woodpecker pipeline: fmt, clippy, tests, then `zot-publish` to `<registry>/lockdown/hub` (D39).
- [x] SQLite schema and migrations (`hub.md`).
- [x] Grafana webhook ingest, alarm state machine, reconciliation with active alerts (startup and every 30 s).
- [x] Grafana API: create the ready-made chains as contact points and the ready-made routes (`routing.md`); read the policy tree; silences; annotations.
- [x] Escalation engine with hub-side timers persisted in SQLite (P6), safety rules, Follow and settle, ack timeout, snooze, raise, `depends`, `kind=event`.
- [x] HA WebSocket: presence, Focus, calendars; iPhone pushes with Acknowledge / Ack with note; action events; people imported from HA (P17).
- [x] MQTT: discovery entities, retained `lockdown/state`, last-will, drill switch.
- [x] `/metrics`, drill endpoint, Phase 1 JSON API and read-only page (P19).
- [x] Tests: the safety rules, and engine scenarios for stories 1, 4, 5, 6, 7, 8 and 9, plus reconciliation, restarts, Mark as triggered, snooze, Reopen and `depends`.
- [ ] Quiet hours for hub-run steps and repeats: read the policies' mute timings and hold below-Level-4 deliveries while one is active (P22).
- [ ] Run against the real Grafana 13.0.2 and Home Assistant, and work through "Things to verify" below.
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
- [ ] Example light automations and blueprints per level, with restore on resolve; hub-offline automation. (First versions are in `homeassistant/`.)
- [ ] Grafana "hub heartbeat missing" rule sent to email; optional dashboard on `/metrics`. (The rule is described in `install.md`.)
- [ ] Nightly backup, retention pruning, install docs. (`install.md` covers Phase 1.)

## Open questions for Dylan
1. Confirm the **Proposed** items in `decisions.md`, especially P6 (hub-side timers), P7 (HA WebSocket API) and the new P15 (the Lockdown policy matches on `severity`) and P18 ("awake" means no Focus is on).

2. `desktop-agent.md` has the agent's resource-budget check running on **GitHub Actions** macOS and Windows runners. With CI on Woodpecker (D39), do you have macOS and Windows Woodpecker agents, or should that one check stay on GitHub Actions?

Answered when Phase 1 started (D37–D42): Docker names and the Mosquitto login are Dylan's to set, with a sample compose file in the repo; images go through Woodpecker CI; HA data reaches Grafana through VictoriaMetrics, which also scrapes the hub; Grafana is 13.0.2; work meetings are in a Google Calendar handled by HA.

## Things to verify while building
- Grafana 13.0.2: the webhook payload (fingerprint, labels, status); that the webhook's labels match the active-alerts API's apart from `__…__` labels (P16); that `route=~"|household"` matches alerts with no route label; whether the "managed by Lockdown" contact points can't be edited in the UI (provenance header); policy tree read/write via the provisioning API; silence create/expire; the smallest workable group wait and repeat interval.
- HA: critical-alert payload for iOS (`push.interruption-level: critical` and/or `sound.critical`), `behavior: textInput` actions, Focus sensor availability, `mobile_app_notification_action` event shape.
- Slint: transparent, click-through, always-on-top windows on both OSes; drawing over macOS full-screen Spaces.
- The idle memory and CPU of tray-icon + Slint against the budget.
- VictoriaMetrics: that it scrapes `lockdown-hub:8080/metrics` over the Docker network.
