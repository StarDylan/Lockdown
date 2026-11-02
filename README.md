# Lockdown

A self-hosted home alarm system with severity levels. **Grafana** decides when something is wrong. A small **Rust hub** decides who hears about it, tracks acks and escalation, and keeps history. **Home Assistant** sends iPhone pushes and changes the lights. Native **desktop agents** on macOS and Windows show toasts, hazard popups and a full-screen **CODE RED** takeover. A **Stream Deck plugin** shows alarm status at a glance.

> Status: **planning complete, no code yet.** Start with [`CLAUDE.md`](CLAUDE.md) and [`docs/roadmap.md`](docs/roadmap.md).

## Documents

| Doc | What's in it |
|---|---|
| [`docs/decisions.md`](docs/decisions.md) | Every decision the owner made, in order, including superseded ones. **Read first.** |
| [`docs/architecture.md`](docs/architecture.md) | Components, data flow, network, who owns which settings, Grafana and Home Assistant integration |
| [`docs/routing.md`](docs/routing.md) | Levels, alarm labels, routes, target chains, routing building blocks, safety rules |
| [`docs/alarm-lifecycle.md`](docs/alarm-lifecycle.md) | Triggered / Acknowledged / Resolved, every action, confirmation sheets, the timeline |
| [`docs/hub.md`](docs/hub.md) | The Rust hub: interfaces, hub web page, chain builder, auth, SQLite schema |
| [`docs/desktop-agent.md`](docs/desktop-agent.md) | Native desktop agent, alert styles, resource budget, Stream Deck plugin |
| [`docs/user-stories.md`](docs/user-stories.md) | Twelve minute-by-minute scenarios plus the scenario catalog |
| [`docs/roadmap.md`](docs/roadmap.md) | Build phases with acceptance criteria, open questions, things to verify |
| [`docs/flows.html`](docs/flows.html) | Visual walkthrough with mock-ups and user stories (open in a browser). If it disagrees with the Markdown docs, the Markdown docs are correct. |

## The plan in one picture

```
 Your data ──▶ Grafana ──webhook──▶ lockdown-hub (Rust, Docker, SQLite) ──▶ Home Assistant ──▶ iPhones, lights
 (HA sensors,   rules, levels,       alarm state, acks, escalation,        (MQTT + HA API)
  servers,      routes, silences     people, presence, chains, history
  calendars)                                │
                                            ├──WebSocket (LAN / Tailscale)──▶ Desktop agents (macOS, Windows)
                                            │                                     └─localhost─▶ Stream Deck plugin
                                            └──▶ Hub web page: alarms, history, chain builder, people, devices
```
