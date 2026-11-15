# Lockdown

A self-hosted home alarm system with severity levels. **Grafana** decides when something is wrong, and so can a **Home Assistant** automation made from a blueprint, or a script. A small **Rust hub** decides who hears about it, tracks acks and escalation, and keeps history. **Home Assistant** sends iPhone pushes and changes the lights. Native **desktop agents** on macOS and Windows show corner cards, hazard popups and a full-screen **CODE RED** takeover. A **Stream Deck plugin** shows alarm status at a glance. Alarms are **E, P-high, P-medium or P-low**; who hears about one, and how, works like PagerDuty: escalation policies, and each person's own notification rules ([`routing.md`](routing.md)).

> Status: **all five phases are built**: the hub and its web page (Phases 1 and 2), the desktop agent (Phase 3), the Stream Deck plugin (Phase 4), and the Home Assistant blueprints, Grafana dashboard and nightly backups (Phase 5). They've been tested against fakes, and still need trying against the real OIDC provider, Grafana, Home Assistant, Mac, Windows PC and Stream Deck (see [`roadmap.md`](roadmap.md)). Agents start with [`../CLAUDE.md`](../CLAUDE.md).

## Documents

| Doc | What's in it |
|---|---|
| [`decisions.md`](decisions.md) | Every decision the owner made, in order, including superseded ones. **Read first.** |
| [`install.md`](install.md) | Installing everything: the hub (compose, OIDC, Grafana, VictoriaMetrics, Home Assistant, CI), backups, the blueprints and dashboard, the desktop agents and the Stream Deck plugin |
| [`architecture.md`](architecture.md) | Components, data flow, network, who owns which settings, Grafana and Home Assistant integration |
| [`routing.md`](routing.md) | Levels, where alarms come from, alarm labels, escalation policies, personal notification rules, safety rules |
| [`alarm-lifecycle.md`](alarm-lifecycle.md) | Triggered / Acknowledged / Resolved, every action, the note, the timeline |
| [`hub.md`](hub.md) | The Rust hub: interfaces, environment, hub web page and sign-in, SQLite schema, escalation engine |
| [`desktop-agent.md`](desktop-agent.md) | Native desktop agent, alert styles, resource budget |
| [`streamdeck.md`](streamdeck.md) | The Stream Deck plugin: installing it, the status key, troubleshooting, working on it |
| [`user-stories.md`](user-stories.md) | Fourteen minute-by-minute scenarios plus the scenario catalog |
| [`roadmap.md`](roadmap.md) | Build phases with acceptance criteria, open questions, things to verify |
| [`flows.html`](flows.html) | Visual walkthrough with mock-ups and user stories (open in a browser). It predates escalation policies and the new levels (D55–D59); the Markdown docs are correct. |

## Repo layout

```
Cargo.toml                    # Rust workspace
crates/protocol/              # shared types: levels, alarm states, agent <-> hub messages
crates/hub/                   # lockdown-hub: src/, templates/, static/, migrations/, Dockerfile
crates/agent/                 # desktop agent for macOS and Windows (not built by default)
streamdeck/                   # Stream Deck plugin (TypeScript)
compose.sample.yml            # sample compose service for the hub
homeassistant/blueprints/     # Home Assistant blueprints (alarm from a state or a number, lights by level, hub offline)
grafana/                      # Grafana dashboard to import
.woodpecker/                  # CI: hub (test, then build and push the image to zot) and streamdeck
docs/                         # everything you're reading
```

## The plan in one picture

```
 Your data ──▶ Grafana ──webhook──▶ lockdown-hub (Rust, Docker, SQLite) ──▶ Home Assistant ──▶ iPhones, lights
 (HA sensors    rules, levels,       alarm state, acks, escalation,        (MQTT + HA API)
  via Victoria- silences            people, policies, rules, history
  Metrics,                                  │
  servers)                                  ├──WebSocket (LAN / Tailscale)──▶ Desktop agents (macOS, Windows)
                                            │                                     └─localhost─▶ Stream Deck plugin
                                            ├──▶ Hub web page: alarms, history, escalation, rules, people
                                            └──/metrics──▶ VictoriaMetrics ──▶ Grafana (hub heartbeat)
```
