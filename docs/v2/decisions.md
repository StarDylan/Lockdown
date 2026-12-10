# Lockdown v2 decision log

v2 is a **rewrite** on the `lockdown-v2` branch, not a change to v1. v1's log (`../decisions.md`) still describes `main`. Where v2 doesn't say otherwise, v1's Owner decisions still hold: Rust, SQLite, OIDC sign-in (D46, D49), 12-hour AM/PM times (D32), lightweight desktop agents (D36), the Stream Deck talking only to its local agent (D35), nothing facing the internet (D9, D10), and files under 300 lines (D51).

- **Owner**: decided by Dylan. Don't change without asking.
- **Proposed**: recommended by an agent and not yet confirmed by Dylan.

## Why v2

| # | Decision | Source |
|---|---|---|
| V1 | v1 strayed too far from PagerDuty in how alerts are triggered and in how it works with Grafana. v2 is **its own independent system, like PagerDuty**: its own trigger API, a better alert page, and **light mode only**, with a **UI that follows PagerDuty's closely** (top nav, an incidents table with filters and bulk actions, and an incident page with a timeline). | Owner |
| V2 | **Keep the clients**: the desktop agent, the Stream Deck plugin and the protocol crate are adapted to v2's model. **The hub and the docs are rewritten.** No v1 data is migrated. | Owner |

## Model

| # | Decision | Source |
|---|---|---|
| V3 | **Grafana is just an alert source.** It sends to a Lockdown integration the same way it sends to PagerDuty. Lockdown owns services, urgency, priority, routing, escalation, maintenance windows and silences. Nothing is synced into Grafana. Replaces D20–D22 and the Grafana half of D44. | Owner |
| V4 | **Trigger API: Lockdown's own friendly API, plus a PagerDuty Events v2-compatible endpoint.** The native API needs only a title and an integration key. The compatible endpoint lets Grafana's built-in PagerDuty contact point, and any other tool that speaks Events v2, work unchanged. | Owner |
| V5 | **PagerDuty's model without on-call schedules**: services; integrations, each with its own key; an escalation policy per service; alerts grouped into incidents by dedup key; and each person's notification rules. No rotations, overrides or teams. | Owner |
| V6 | **Urgency and priority, as in PagerDuty.** Urgency (high or low) decides who is notified and how. Priority (P1 to P5) is for triage and sorting. Each service sets a default urgency, which the API or the source's severity can override. Replaces v1's E / P-high / P-medium / P-low (D63). | Owner |
| V7 | **The desktop is a contact method.** Each computer is a contact method with a style (banner, popup or full CODE RED takeover). A person's notification rules pick one per urgency, e.g. "high urgency: Mac takeover immediately, iPhone critical push after 2 minutes". | Owner |
| V8 | **No hard-wired safety rules.** Notifications follow the policy and the person's rules exactly, as in PagerDuty. v1's safety rules (`../routing.md`) are dropped. | Owner |

## Home Assistant

| # | Decision | Source |
|---|---|---|
| V9 | **A custom Home Assistant integration** (HACS, Python) replaces the blueprints and MQTT. It does four things: **(a)** Lockdown lists HA's notify services and scripts, and people pick them as **contact methods** in their notification rules (e.g. a critical push to Dylan's iPhone, or `script.flash_office_red`); **(b)** HA services `lockdown.trigger`, `lockdown.acknowledge` and `lockdown.resolve`; **(c)** **Lockdown entities** in HA (open incidents, highest urgency and so on) for dashboards and light automations; **(d)** HA **presence** (home, awake, in a meeting, at a computer) as conditions on notification rules, as in D45. | Owner |
| V10 | **MQTT and Mosquitto are dropped.** The HA integration talks to Lockdown over its API and a WebSocket. | Owner |

## Build

| # | Decision | Source |
|---|---|---|
| V11 | **The web UI stays server-rendered (Rust templates + htmx + SSE)** in one binary with no JS build step, restyled after PagerDuty. | Owner |
| V12 | **The UI mockup comes first** (`mockup/`), to settle the look before the spec and the hub are written. | Owner |
| V13 | The HA integration is Python because Home Assistant requires it, in the same way the Stream Deck plugin is TypeScript. | Proposed |

## Proposed while writing the spec

Dylan said the mockup "looks good" without answering the four follow-up questions, so the mockup's answers are used and recorded here as Proposed.

| # | Proposal | Why |
|---|---|---|
| V14 | **Assignees accumulate.** When escalation reaches a later layer, its people are added and earlier assignees stay assigned. The first ack stops everything, and whoever acked becomes the only assignee. | As mocked (Dylan and Sam both assigned). In a household, the first person told is still the best one to act |
| V15 | **Drills stay.** Start them from the Incidents page; they're labelled DRILL everywhere. | As mocked. Testing the setup end to end matters more once the safety rules are gone (V8) |
| V16 | **Integration keys go in the `Authorization` header or at the end of the URL.** | The friendliest option for tools that can only call a URL |
| V17 | **Keep `/healthz` and a small `/metrics`; drop v1's Grafana dashboard** of Lockdown's own health. | The Incidents page is the dashboard now |
| V18 | **The v2 hub replaces `crates/hub` in place**, with the same crate name, Dockerfile path and CI. v1 stays on `main`. | CI and deployment keep working without changes |
| V19 | **The HA integration connects to the hub** over a WebSocket, set up in HA's UI with a connection token from the hub page. No HA token goes in compose. | Everything stays in a GUI, and it removes a secret |
| V20 | **Integration keys are stored hashed** (SHA-256) and shown in full only when created or rotated. | The keys are bearer secrets |
| V21 | **Alerts during a maintenance window are recorded as suppressed** and open no incident. | PagerDuty drops them; keeping them answers "did anything happen while I was working on it?" |
| V22 | **Timers are rows in SQLite** (`jobs`), so a restart loses none. | v1 rebuilt its timers from state, which was harder to test |
| V23 | **The first sign-in creates the person.** There's no linking step. | v1's linking page existed only because people were made before they signed in |
| V24 | **The trigger API answers with plain-language errors** and accepts common alternative field names (`summary`, `message`, `dedup_key`, `ack`). | "Way more friendly" (V1) |
| V25 | **Each service has a Trigger an alert page** that sends through the same parser and engine as `POST /api/v2/alerts`, optionally as one of the service's integrations, and shows the same call as curl, Python, a Home Assistant action (a `rest_command` until phase 3) and JavaScript. There's no separately labelled test alert. | Dylan asked to trigger from the UI "the same as the API" and to see the options, and said a "test" path isn't needed |
| V26 | **Reassign and Escalate put an acknowledged incident back to triggered.** | The new assignees are being asked to act, so their rules must run |
| V27 | **A rule can target "every desktop" or "every phone"** instead of one contact method; new people's default rules do. | The defaults work as soon as a device is added, with no rules to edit |
| V28 | **Until the HA integration exists, HA contact methods are typed in** (service or script name), and deliveries are recorded as not connected. Since phase 3 they're picked from what HA reports, and typing them in stays as a fallback. | Phase 2 can be built and tested before phase 3 |
| V29 | **Anyone signed in can start, plan and end maintenance;** escalation policies and service settings stay admin-only. | Whoever is working on the freezer is the one who knows to silence it |
| V30 | **A push's Acknowledge action names the incident and the contact method** (`LOCKDOWN_ACK_1041_7`), and the hub records the acknowledgement as that method's person. | HA's notification-action event doesn't say whose phone it was reliably; the contact method does |
| V31 | **Notify services aren't told when an incident is acknowledged or resolved.** Phones are cleared by tag and scripts run again with the new event. | A TV or speaker announcing "resolved" is noise; a script needs it to put the lights back |
| V32 | **The integration's tests live in `tests/lockdown_ha/`**, use `pytest-homeassistant-custom-component` against a fake hub, and are linted with ruff (`ruff.toml`). | A folder named `homeassistant` would shadow HA's package; ruff is HA's own linter |
| V33 | **One HA connection per hub.** A new connection token, once used, replaces the old link, and the hub page's **Disconnect** forgets it, so HA asks for a new token (reauth). | One household, one Home Assistant |
| V34 | **A desktop delivery is sent only when the agent confirms it** with `shown` (10 seconds), and failed otherwise; a computer that isn't connected is recorded as not connected. The other rules carry on either way. | "Sent" should mean it was on the screen, as a push's "sent" means HA took it |
| V35 | **At a computer is yes if any of the person's paired computers is online and in use, no if none is, unknown with no paired computer.** The hub keeps the paired computers in memory so presence never waits on the database. | A computer that's off or asleep isn't being sat at; rules read presence inside the engine's transaction |
| V36 | **A desktop alert closes when the incident is acknowledged by anyone or resolved**, and a takeover then becomes the frame and bar (D31) until it resolves. v1's per-person CODE RED (D18) is gone. | Acknowledging stops escalation for everyone, as in PagerDuty |
| V37 | **Desktops can't be typed in as contact methods; pairing makes them**, and unpairing deletes them. An admin can pair a computer for someone else. The siren plays only with a takeover. | A desktop contact method without an agent could never be reached |
