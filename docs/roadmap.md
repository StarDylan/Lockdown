# Roadmap

v2 was built on the `lockdown-v2` branch in five phases, then merged into `main`. Each phase ends with `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` passing, and with the docs matching the code.

## Phase 1: core hub, trigger API and incident pages  ✓ built
The v1 hub was removed, and a new `crates/hub` was written with the same crate name, Dockerfile path and CI (V18).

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

## Phase 3: Home Assistant  ✓ built
- [x] Hub: `/api/v2/ha/ws`, connection tokens, catalog storage, presence watching, the HA sender, push actions.
- [x] `custom_components/lockdown` (Python), `hacs.json`, config flow, actions, entities and notification-action relay; pytest suite; `.woodpecker/homeassistant.yaml`.
- [x] Presence tab and conditions running for real.

**Done when** an HA automation calling `lockdown.trigger` sends a critical push to Dylan's iPhone, whose Acknowledge button acknowledges the incident. ✓ Checked three ways. The hub's test (`ha/tests/mod.rs`) runs it against a fake HA, and the integration's tests run its side against a fake hub. Then the real integration, under HA's test harness, ran against a real local hub: it was set up through the config flow with a token from the hub page, `lockdown.trigger` sent a critical push and ran the lights script, pressing Acknowledge acknowledged as Dylan and cleared the push, `lockdown.resolve` closed it, and presence read a `person` entity. Still to try for real: HACS on Dylan's Home Assistant and a real iPhone.

Notes from building it:
- The Acknowledge action is `LOCKDOWN_ACK_<incident>_<contact method>`, so the hub knows exactly whose phone it was (V30).
- Notify services (a TV, a speaker) aren't told about acknowledgements or resolves (V31); phones are cleared and scripts run again.
- The integration's tests are in `tests/lockdown_ha/` (not under a folder named `homeassistant`, which would shadow HA's own package), linted with ruff (V32).
- The trigger page's Home Assistant example is now a `lockdown.trigger` action rather than a `rest_command`.

## Phase 4: desktop agent and Stream Deck  ✓ built
- [x] Protocol v2 (`clients.md`): `Urgency`, `Priority` and `Colour` replace `Level`; `notify`, `close`, `shown`, `resolve`.
- [x] The hub's agent WebSocket (`/ws/agent`) and pairing (`/devices/link`, `/devices/token`, People › person › Pair a computer).
- [x] The agent adapted: styles per delivery, close, resolve, the tray list of incidents and Open in browser.
- [x] The Stream Deck status message and fixture updated on both sides.

**Done when** a high-urgency incident takes over the Mac's screen through Dylan's rule, and acknowledging it there stops his iPhone push rule. This is checked by hand on the Mac and the PC (D43). The hub's side is tested (`agents/tests/mod.rs`): with Dylan's iPhone rule after 5 minutes, a P1 incident sends his paired Mac a takeover, the Mac's `shown` records it as sent, its `ack` acknowledges as Dylan and closes the alert, and 6 minutes later the iPhone rule hasn't fired. The agent builds and passes clippy for macOS and Windows and its tests on Linux; **still to do by hand: pair the Mac and the PC and watch the takeover, the frame and the tray**.

Notes from building it:
- Presence never queries the database: the agent hub keeps the paired computers in memory, because rules read presence inside the engine's transaction (V35).
- A delivery to a computer counts as sent only once the agent says `shown` (V34).
- An alert closes when the incident is acknowledged by anyone, not only by this computer's person (V36).
- The siren plays only with a takeover; banners and popups are silent (V37).

## Phase 5: finish  ✓ built
- [x] The scripts API (`api.md` § Scripts API): personal tokens made on **People › (person) › API tokens**, and reading, acknowledging, resolving, escalating, snoozing and adding notes to incidents (V38, V39).
- [x] `install.md`, the compose sample, nightly backups (V40) and `/metrics` for VictoriaMetrics (V41).
- [x] v1's docs, HA blueprints and Grafana dashboard removed; the docs moved from `docs/v2/` to `docs/`; `docs/README.md` and `CLAUDE.md` rewritten (V42).
- [x] CI is the same as `main`'s, so the branch merges as a fast-forward and the pipelines run unchanged.

**Done when** a script with a personal token can list its person's incidents and resolve one, and the hub backs itself up overnight. ✓ The scripts API's tests (`api/scripts/tests.rs`) list, filter, acknowledge, snooze, note and resolve as Sam, and check the errors; the token page's tests (`web/tests/phase5.rs`) make and revoke tokens; the backup tests (`backup/tests.rs`) write a real copy, keep 14 and report a failure.

## After first use  ✓ built
Dylan's fixes after trying the merged v2 (V43 to V54). The phase notes above describe what was built then; where they mention priority, drills or the Trigger an alert page, these replace them.

- [x] One urgency in three levels, Emergency, Urgent and Can wait, with rules per level and no priority (V43), and one fixed severity mapping (V44). Migration `0006_levels.sql` moves existing incidents, services and rules over.
- [x] No drills anywhere (V45): hub, agent, Home Assistant integration and docs.
- [x] Maintenance for services or Everything, with a start and a length, editable, and what it held back on the window's page (V46).
- [x] Notes editable by their writer (V47); skipped and failed notifications highlighted; Live is a status; Snooze is a menu (V48).
- [x] One New incident page with the API's options under Advanced (V49).
- [x] Rules edited in place (V50); the avatar menu, and policies on a person's page (V51).
- [x] Lists as rows on phones and desktops, a service's own All incidents tab, deleting integrations, pointing a second integration of a kind at the first, and the Integrations page for the hub's own connections (V52).
- [x] Pairing a computer no longer fails with a cross-site error at the agent's callback (V54).

**Done when** the pages look right on a phone and a desktop and the tests cover the new behaviour. ✓ Engine scenarios for the fixed mapping, editing notes and Everything windows; page tests in `web/tests/fixes.rs`; pairing's htmx path in `agents/tests/pairing.rs`. Checked in Chromium at 1280 and 390 px wide.

## Resolved notifications and the health check  ✓ built
- [x] A Resolved rule list per person, run once when an incident resolves for everyone assigned or notified but the resolver, with defaults for everyone (V59). Migration `0008_resolved_and_heartbeats.sql`. The agent shows a green banner for a minute.
- [x] The hourly health check to `LOCKDOWN_HEARTBEAT_URL` (V60), integrations that expect an event every N hours or only send heartbeats, and the Grafana watchdog guide (V61).

**Done when** the engine, HA, agent, page and health check tests cover it. ✓ `engine/tests/resolved.rs`, `health/tests.rs`, `web/tests/health.rs`, and new cases in `ha/tests/more.rs` and `agents/tests/mod.rs`.

## Still to try for real
- Sign-in with Dylan's OIDC provider, and the image from CI on the Docker host.
- Grafana's PagerDuty contact point sending to `/v2/enqueue`.
- HACS on Dylan's Home Assistant, and a critical push to a real iPhone whose Acknowledge button acknowledges.
- The desktop agent on the Mac and the PC: pairing, the takeover, the frame and bar, the tray, the resource budget (D36, D43), and the Stream Deck key. Also the green Resolved banner, which closes by itself after a minute.
- The health check reporting to Cronitor, and the Grafana watchdog keeping its heartbeat-only integration from going quiet.

## Open questions and things to verify
- **Grafana's PagerDuty contact point needs to accept a custom API URL** on Dylan's Grafana 13.0.2. If it doesn't, Grafana's generic **Webhook** contact point can post to `POST /api/v2/grafana/{key}`, a small adapter for Grafana's webhook body.
- Do the iOS critical-alert fields in `homeassistant.md` still match the current HA Companion app?
- Can HACS install from a repository that also holds Rust and TypeScript? It should, as long as `custom_components/` is at the root.
