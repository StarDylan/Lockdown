# Roadmap

## Repo layout
```
Cargo.toml                 # workspace
crates/protocol/           # shared types: agent <-> hub messages, levels, alarm states
crates/hub/                # lockdown-hub (axum, sqlx, rumqttc); migrations/, Dockerfile
crates/agent/              # desktop agent (tray-icon/muda, Slint), Phase 3
streamdeck/                # TypeScript Stream Deck plugin, Phase 4
homeassistant/blueprints/  # lights-by-level and hub-offline blueprints, Phase 5
grafana/                   # importable hub dashboard, Phase 5
compose.sample.yml         # sample compose service (D38)
.woodpecker/hub.yaml       # CI: test, build and push the hub image (D39)
.woodpecker/streamdeck.yaml  # CI: type-check, test and validate the plugin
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
- [x] `/metrics` and drills.
- [x] Tests: the safety rules, and engine scenarios for stories 1, 4, 5, 6, 7, 8 and 9, plus reconciliation, restarts, Mark as triggered, snooze, Reopen and `depends`.
- [x] Quiet hours for hub-run steps, repeats, Follow and re-alerts: the hub reads Grafana's mute timings and holds below-Level-5 deliveries until they end (P22).
- [ ] Run against the real Grafana 13.0.2 and Home Assistant, and work through "Things to verify" below.
- **Done when:** user stories 1, 5, 6, 7, 8 (phone + lights parts), 9 and 12 work end to end against the real Grafana and HA, and the safety rules have tests.

## Phase 2: hub web page (built, D44)
- [x] OIDC sign-in (D46), admin from the `lockdown-admin` group (D49), sessions, first-sign-in linking (P28).
- [x] Alarms (live), alarm detail and timeline, confirmation sheets for every action (`alarm-lifecycle.md`), history.
- [x] Chain builder with live preview, save and sync, test, duplicate, delete.
- [x] Routes page (steps from Grafana; raise and ack timeout set here).
- [x] People with any-entity presence pickers that show what each entity says now (D45), test push; audit log; settings with connection status and drills.
- [x] Guide page: making a Grafana alert rule, step by step, with explanations in drop-downs.
- [x] Devices: Settings › Desktop computers lists and revokes them (D47).
- [ ] Try it against the real OIDC provider, Grafana and HA.
- **Done when:** every action in `alarm-lifecycle.md` works from the page with notes recorded, and a custom chain built in the page appears and works in Grafana's policy editor.

## Phase 3: desktop agent (macOS + Windows)
- [x] Hub side: computer linking (`/devices/link`, `/devices/token`, P34), `/ws/agent` (Welcome, list on change, alerts, ping, acks, presence, "alarms showing"), desktop deliveries, Follow on a computer coming and going, the per-computer MQTT entities, and engine scenarios for them.
- [x] The agent (`crates/agent`): sign-in through the hub's link page in the system browser, then a long-lived device token in the Keychain or Credential Manager (D47); WebSocket, reconnect with growing gaps, sleep and wake handling (P37).
- [x] Toast, hazard popup, CODE RED takeover (D54), frame and bar (Windows AppBar, macOS floating bar or pill), confirmation sheets, tray list, settings.
- [x] Computer signals only (D48): someone using it (idle and lock) and which alarms it's showing, sent only on change.
- [x] Local socket for the Stream Deck (P39).
- [x] Tried on Linux against a real hub: CODE RED, popup, toast, ack through the Stream Deck socket (recorded on the hub with the computer), red then amber frame and bar, resolve, hub restart and reconnect, revoked token opening Settings.
- [x] First run on the Windows PC: sign-in, CODE RED, ack and the bar work. Fixed after it: the bar now takes the very top of each monitor (a killed agent's stale AppBar strip pushed it down), and the frame and CODE RED stay over the taskbar; softer, quieter siren; darker CODE RED.
- [ ] Still to check on the Windows PC: the bar on the second monitor, the tray menu staying open, the siren.
- [ ] Build and run on the Mac: the menu-bar icon, CODE RED and the frame over a full-screen app, the bar and toasts on an external monitor beside the Retina screen (now placed in points), the Keychain prompt, the siren.
- [ ] Resource-budget check by hand on the Mac and the Windows PC (the agents don't run in CI, D43).
- **Done when:** all 12 user stories pass, including stories 2 and 3 (presence-driven), and the agent stays within budget on both computers.

## Phase 4: Stream Deck plugin (built)
- [x] `streamdeck/`: Elgato SDK 3 (Stream Deck 7.1+, Node 24), bundled by esbuild (P46). Talks only to the agent's local socket, re-reading `streamdeck.json` on every reconnect.
- [x] Status key (grey, green, amber, flashing red, with the count; P45), per-alarm keys that fill by position (P43), and the optional All clear and Test alarm keys, which open the hub page through the agent (P44). Keys are redrawn only when their image changes.
- [x] Agent side: `open_all_clear` and `open_test_alarm`; a second press on an already-acked alarm closes its sheet.
- [x] Tests: the key logic and drawings, the agent connection against a fake agent socket, and the built plugin end to end against a fake Stream Deck app. A fixture shared with `crates/protocol` keeps the message types in step. CI: `.woodpecker/streamdeck.yaml`.
- [x] CI builds the installer on `main` and publishes it to S3 with `artifact-publish` (`public` bucket, `lockdown/streamdeck/branch/main/`).
- [ ] Install it on the Mac and the Windows PC beside the agent (the `.streamDeckPlugin` from S3) and try story 11.
- **Done when:** story 11 works on a real Stream Deck, and the keys follow the alarms within a second.

## Phase 5: Home Assistant pieces and hardening (built)
- [x] Blueprints: lights by level, restored when it clears, and hub offline (P47).
- [x] Grafana dashboard on `/metrics` to import (P48). The "hub heartbeat missing" rule is made in Grafana, sent to email (`install.md`).
- [x] Nightly backup and retention pruning (P42), shown in Settings.
- [x] Install docs cover the hub, the agents, the Stream Deck plugin (`streamdeck.md`), the blueprints, the dashboard and restoring a backup.
- [ ] Import the blueprints into the real HA and make the heartbeat rule in the real Grafana; check story 12 end to end.

## Open questions for Dylan
1. **Missed meeting (story 2)** used the microphone, which D48 drops. Proposed replacement: "a meeting is in progress and Dylan's computer has been idle for 2 minutes", from the calendar entity and the agent's "in use" entity in HA. Is that right, or should story 2 go?
2. Confirm the **Proposed** items in `decisions.md`, especially P6 (hub-side timers), P7 (HA WebSocket API) and the new P15 (the Lockdown policy matches on `severity`) and P18 ("awake" means no Focus is on).

Answered when Phase 1 started (D37–D42): Docker names and the Mosquitto login are Dylan's to set, with a sample compose file in the repo; images go through Woodpecker CI; HA data reaches Grafana through VictoriaMetrics, which also scrapes the hub; Grafana is 13.0.2; work meetings are in a Google Calendar handled by HA. Later (D43): the desktop agents don't run in CI.

## Things to verify while building
- Grafana 13.0.2: the webhook payload (fingerprint, labels, status); that the webhook's labels match the active-alerts API's apart from `__…__` labels (P16); that `route=~"|household"` matches alerts with no route label; whether the "managed by Lockdown" contact points can't be edited in the UI (provenance header); policy tree read/write via the provisioning API; silence create/expire; the smallest workable group wait and repeat interval; whether Grafana's own notifications inherit a route policy's mute timings into its step policies the way the hub does (P22), and whether its mute-timing form saves an overnight range as one `22:00`–`07:00` range or as two.
- HA: critical-alert payload for iOS (`push.interruption-level: critical` and/or `sound.critical`), `behavior: textInput` actions, Focus sensor availability, `mobile_app_notification_action` event shape.
- Slint: click-through edges, always-on-top windows and CODE RED's see-through dark part on both OSes (the software renderer may draw it solid); drawing over macOS full-screen Spaces; that sheets appear above CODE RED on Windows.
- The agent: AppBar placement with a second monitor; macOS menu-bar height on a notched MacBook; the siren loop; sleep and wake on both; CODE RED's CPU use while it animates on a 4K screen.
- The idle memory and CPU of tray-icon + Slint against the budget.
- VictoriaMetrics: that it scrapes `lockdown-hub:8080/metrics` over the Docker network.
