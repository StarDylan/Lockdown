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
