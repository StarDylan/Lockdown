# Roadmap (v2)

v2 is built on the `lockdown-v2` branch in five phases. Each phase ends with `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` passing, and with the docs matching the code.

## Phase 1: core hub, trigger API and incident pages  ✓ built
The v1 hub is removed from this branch (it stays on `main`), and a new `crates/hub` is written with the same crate name, Dockerfile path and CI (V18).

- [x] Schema: people, sessions, services, integrations, alerts, incidents, log entries, settings, audit log.
- [x] OIDC sign-in, reused from v1. The first sign-in creates the person (V23), and the admin flag follows `lockdown-admin`.
- [x] Services: list, create and edit (admin), with default urgency and grouping window.
- [x] Integrations: create, rotate and delete (admin). The key is shown once and stored hashed (V20).
- [x] Engine: ingest (dedup, grouping, urgency and priority with the default severity mapping), acknowledge, un-acknowledge, resolve, notes, urgency and priority changes, and auto-resolving an incident when all its alerts resolve.
- [x] Trigger API: `POST /api/v2/alerts` (header key or path key, JSON or plain text) and `POST /v2/enqueue` (Events v2), with the errors in `api.md`.
- [x] Pages: Incidents (tiles, filters, bulk acknowledge and resolve), Incident (alerts, timeline, notes, actions), Services, Service (activity, integrations with examples, settings), Integrations. Light mode, matching the mockup.
- [x] SSE live updates, `/healthz`, and a small `/metrics`.
- [x] Tests: engine scenarios with a fake clock, API shapes and errors, page rendering, sign-in guard.

**Done when** a curl copied from a service page opens an incident that appears live on the Incidents page, and acknowledging, resolving and re-triggering it behave as `model.md` says. ✓ Checked by hand on a local hub with curl and Chromium. Still to try for real: Dylan's OIDC provider, and Grafana's PagerDuty contact point.

Notes from building it:
- The nav shows only the sections that exist (Incidents, Services, Integrations). Escalation Policies, People and Maintenance join it in phase 2.
- There's no "Assigned to me" filter or tile until assignment exists (phase 2). The fourth tile counts open incidents instead.
- Links in alerts are kept only if they start with `http://` or `https://`.
- Until the HA integration exists (phase 3), Home Assistant can send alerts with a `rest_command` that calls the Lockdown API.

## Phase 2: escalation and notifications  ✓ built
- [x] Escalation policies (layers, repeat), with assignment and escalation.
- [x] People pages, contact methods (desktop and HA kinds, though deliveries go nowhere until phases 3 and 4), and notification rules with conditions.
- [x] The `jobs` table and timer loop: rules, repeats, escalation, trigger delay, ack timeout, snooze and auto-resolve.
- [x] Reassign, Escalate, Snooze and Merge, single and bulk.
- [x] Maintenance windows and suppressed alerts; drills; the severity-mapping editor.
- [x] A delivery trait with fake senders; engine scenarios for every row of `notifications.md`.
- [x] A **Trigger an alert** page on each service (V25), added at Dylan's request.

**Done when** the engine tests cover the freezer story in the mockup's timeline end to end. ✓ `engine/tests/escalation.rs` runs it: the alert, grouping, layer 1, the rules with their conditions, escalation to layer 2, the ack, and the resolve notices.

Notes from building it:
- Until phase 3, HA contact methods (push, notify, script) are typed in by hand (V28), and every delivery is recorded as **not connected**. Until phases 3 and 4, every presence signal is unknown, so rules with conditions run anyway and the timeline says so.
- New people's default rules name "every desktop" and "every phone" rather than a contact method, so they work as soon as a method is added (V27).
- A condition that is false skips that one notification; a repeating rule tries again at its next repeat.
- Reassign and Escalate put an acknowledged incident back to triggered, because someone new is being asked to act (V26).
- There's no separate "test alert" path. Dylan tests with the trigger page, and context says it's a test.
- Anyone signed in can start or end maintenance (V29). Escalation policies and service settings are admin-only.

## Phase 3: Home Assistant  ← next
- Hub: `/api/v2/ha/ws`, connection tokens, catalog storage, presence watching, the HA sender, push actions.
- `custom_components/lockdown` (Python), `hacs.json`, config flow, actions, entities and notification-action relay; pytest suite; `.woodpecker/homeassistant.yaml`.
- Presence tab and conditions running for real.

**Done when** an HA automation calling `lockdown.trigger` sends a critical push to Dylan's iPhone, whose Acknowledge button acknowledges the incident.

## Phase 4: desktop agent and Stream Deck
- Protocol v2 (`clients.md`): `Urgency` and `Priority` replace `Level`.
- The hub's agent WebSocket and pairing.
- The agent adapted: styles per delivery, close, resolve, and the tray list of incidents.
- The Stream Deck status message and fixture updated on both sides.

**Done when** a high-urgency incident takes over the Mac's screen through Dylan's rule, and acknowledging it there stops his iPhone push rule. This is checked by hand on the Mac and the PC (D43).

## Phase 5: finish
- The scripts API: personal tokens, and reading and acting on incidents.
- `install.md` for v2, the compose sample, backups, and `/metrics` for VictoriaMetrics.
- Remove the v1 docs and `homeassistant/` blueprints from the branch. Rewrite `docs/README.md` and `CLAUDE.md` fully.

## Open questions and things to verify
- **Grafana's PagerDuty contact point needs to accept a custom API URL** on Dylan's Grafana 13.0.2. If it doesn't, Grafana's generic **Webhook** contact point can post to `POST /api/v2/grafana/{key}`, a small adapter for Grafana's webhook body.
- Do the iOS critical-alert fields in `homeassistant.md` still match the current HA Companion app?
- Can HACS install from a repository that also holds Rust and TypeScript? It should, as long as `custom_components/` is at the root.
