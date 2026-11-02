# Lockdown

A self-hosted home alarm system with severity levels. **Grafana** decides when something is wrong. A small **Rust hub** decides who hears about it, tracks acks and escalation, and keeps history. **Home Assistant** sends iPhone pushes and changes the lights. Native **desktop agents** on macOS and Windows show toasts, hazard popups and a full-screen **CODE RED** takeover. A **Stream Deck plugin** shows alarm status at a glance.

> Status: **the hub and its web page (Phases 1 and 2) are built** and tested against fakes; they still need a run against the real OIDC provider, Grafana and Home Assistant (see [`roadmap.md`](roadmap.md)). Agents start with [`../CLAUDE.md`](../CLAUDE.md).

## Documents

| Doc | What's in it |
|---|---|
| [`decisions.md`](decisions.md) | Every decision the owner made, in order, including superseded ones. **Read first.** |
| [`install.md`](install.md) | Running the hub: compose, OIDC sign-in, Grafana service account, VictoriaMetrics scrape, Home Assistant and calendar setup, CI |
| [`architecture.md`](architecture.md) | Components, data flow, network, who owns which settings, Grafana and Home Assistant integration |
| [`routing.md`](routing.md) | Levels, alarm labels, routes, target chains, routing building blocks, safety rules |
| [`alarm-lifecycle.md`](alarm-lifecycle.md) | Triggered / Acknowledged / Resolved, every action, confirmation sheets, the timeline |
| [`hub.md`](hub.md) | The Rust hub: interfaces, environment, hub web page and sign-in, SQLite schema, escalation engine |
| [`desktop-agent.md`](desktop-agent.md) | Native desktop agent, alert styles, resource budget, Stream Deck plugin |
| [`user-stories.md`](user-stories.md) | Twelve minute-by-minute scenarios plus the scenario catalog |
| [`roadmap.md`](roadmap.md) | Build phases with acceptance criteria, open questions, things to verify |
| [`flows.html`](flows.html) | Visual walkthrough with mock-ups and user stories (open in a browser). If it disagrees with the Markdown docs, the Markdown docs are correct. |

## Repo layout

```
Cargo.toml                    # Rust workspace
crates/protocol/              # shared types: levels, alarm states, agent <-> hub messages
crates/hub/                   # lockdown-hub: src/, templates/, static/, migrations/, Dockerfile
compose.sample.yml            # sample compose service for the hub
homeassistant/                # example automations (lights by level, hub offline)
.woodpecker/hub.yaml          # CI: test, then build and push the hub image to zot
docs/                         # everything you're reading
```

## The plan in one picture

```
 Your data ──▶ Grafana ──webhook──▶ lockdown-hub (Rust, Docker, SQLite) ──▶ Home Assistant ──▶ iPhones, lights
 (HA sensors    rules, levels,       alarm state, acks, escalation,        (MQTT + HA API)
  via Victoria- routes, silences     people, presence, chains, history
  Metrics,                                  │
  servers)                                  ├──WebSocket (LAN / Tailscale)──▶ Desktop agents (macOS, Windows)
                                            │                                     └─localhost─▶ Stream Deck plugin
                                            ├──▶ Hub web page: alarms, history, chain builder, people, devices
                                            └──/metrics──▶ VictoriaMetrics ──▶ Grafana (hub heartbeat)
```
