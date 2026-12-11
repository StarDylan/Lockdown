# Lockdown

A small, self-hosted incident system for a household, in the style of PagerDuty. Anything can send it alerts: Grafana's alert rules, Home Assistant automations, or a curl in a script. It groups them into incidents on **services**, follows each service's **escalation policy**, and tells people the way their own **notification rules** say: a critical push to a phone, a Home Assistant script that turns the lights red, or a banner, popup or full-screen CODE RED takeover on their computer. A Stream Deck key shows the state at a glance. The pages are light mode only and follow PagerDuty's layout.

Status: **all five phases are built** ([`roadmap.md`](roadmap.md)). What's left is trying it against the real systems: Dylan's OIDC provider and Grafana, HACS on Home Assistant with a real iPhone, and the desktop agent on the Mac and the Windows PC.

| Doc | What's in it |
|---|---|
| [`decisions.md`](decisions.md) | Every decision, with who made it. **Read first** |
| [`install.md`](install.md) | Installing the hub, connecting sources, Home Assistant and computers, monitoring and backups |
| [`architecture.md`](architecture.md) | Components, data flow, who owns what, network, environment, hub layout |
| [`model.md`](model.md) | Services, integrations, alerts, incidents; urgency; dedup and grouping; states and actions; opening one by hand |
| [`api.md`](api.md) | The trigger API, the Events v2-compatible endpoint, Grafana setup, and the scripts API |
| [`notifications.md`](notifications.md) | Escalation policies, contact methods, notification rules, presence, timers, maintenance windows |
| [`homeassistant.md`](homeassistant.md) | The HACS integration: setup, connection, pushes, actions, entities |
| [`clients.md`](clients.md) | The desktop agent and the Stream Deck plugin |
| [`ui.md`](ui.md) | Page rules and routes |
| [`roadmap.md`](roadmap.md) | What was built in each phase, and what's still to try for real |

The mockup in [`mockup/`](mockup/) set the look; open its pages in a browser.

## Repository

```
crates/hub/            # the hub: Rust (axum, sqlx SQLite, askama + htmx), its Dockerfile and migrations
crates/protocol/       # messages shared by the hub, the desktop agent and the Stream Deck plugin
crates/agent/          # the desktop agent for macOS and Windows (Rust, Slint); not built by default
streamdeck/            # the Stream Deck plugin (TypeScript, Elgato's SDK)
custom_components/     # the Home Assistant integration (Python), installed with HACS (hacs.json)
tests/lockdown_ha/     # the integration's tests, against a fake hub
compose.sample.yml     # the hub's compose service: connection details and secrets only
.woodpecker/           # CI: hub.yaml, streamdeck.yaml, homeassistant.yaml
```
