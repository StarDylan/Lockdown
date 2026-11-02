# Architecture

## Components

| Component | Tech | Runs on | Job |
|---|---|---|---|
| **Grafana** (existing) | — | Docker host | Alert rules, levels (labels), routes (notification policies), quiet hours (mute timings), silences |
| **lockdown-hub** | Rust (axum, tokio, sqlx/SQLite, rumqttc) | Docker host, same network as Grafana, HA and Mosquitto | Alarm state machine, escalation timers, audience/presence resolution, deliveries, acks and actions, history, hub web page, chain builder, people and devices |
| **Mosquitto** (existing) | — | Docker host, internal network only | HA discovery entities, retained alarm state for light automations, hub last-will |
| **Home Assistant** (existing) | — | Docker host | Inputs: sensor data (to Grafana), people's home/away, iOS Focus, calendars. Outputs: iPhone pushes (Companion app), lights |
| **Desktop agent** | Native Rust (tray-icon/muda, Slint) | Dylan's Mac, the household's Windows PC | Alerts, tray list, action sheets, presence reports, local socket for the Stream Deck |
| **Stream Deck plugin** | TypeScript (Elgato SDK) | Any computer with a Stream Deck | Status key and per-alarm keys. Talks only to the local agent |

## Data flow

```
                       ┌────────────── Docker host (one compose network) ───────────────┐
 HA sensors ──▶ VictoriaMetrics ──▶ Grafana (13.0.2)                                     │
                       │                       │ webhook (fired / resolved, per contact point)
                       │                       ▼                                          │
                       │                lockdown-hub ◀──── HA WebSocket API ────▶ Home Assistant
                       │                 SQLite /data      (presence, Focus, calendars,    │  ├─ iPhone pushes
                       │                       │            notify, action events)         │  └─ lights (automations
                       │                       ├─── MQTT ───▶ Mosquitto ──▶ HA ────────────┘     read lockdown/state)
                       │                       │    (discovery, lockdown/state, last-will)
                       │                       ├─── Grafana API: read policy tree, provision chains as contact
                       │                       │    points, create/remove silences, annotations, read active alerts
                       └───────────────────────┼─────────────────────────────────────────────┘
                                               │ one port, LAN + tailnet only (HTTP page + agent WebSocket)
                              ┌────────────────┴────────────────┐
                        Desktop agent (Mac)               Desktop agent (Windows)
                              └─ localhost ─▶ Stream Deck plugin
```

### The life of one alarm
1. A Grafana rule fires. Urgent rules use a 10 s evaluation interval and no pending period.
2. Grafana's policy tree matches the `route` label, and step 1's contact point (a hub chain) receives the webhook.
3. The hub records the alarm (keyed by Grafana's fingerprint), works out its level, and resolves the chain into people and devices *right now*, using presence.
4. Pushes go through HA (critical alerts for Level 4+, with Acknowledge / Ack with note buttons). Desktop alerts go over the agent WebSocket. Lights react to the retained `lockdown/state` on MQTT.
5. The hub runs repeats and later steps from the policy definitions (P6). It skips people who have acked, and skips later steps once anyone has acked.
6. The alarm ends when Grafana sends `resolved` or someone presses **All clear**. All clear also creates a Grafana silence until the source recovers. Screens clear, the lights go back to how they were, and its alerts are removed from the phones of the people who were notified, without a new push (D53).

## Who owns what
Each kind of setting is edited in exactly one place.

| Owner | Owns |
|---|---|
| Grafana | Alarm rules, levels (`severity` label), routes (policies and steps), quiet hours, silences |
| Hub | People, devices, chains, alarm state, actions and notes, delivery history, settings |
| Home Assistant | Sensor data and presence (inputs); iPhone delivery and light behaviour (outputs) |

## Network and security
- Mosquitto is on the internal Docker network only (D9).
- The hub publishes one port, bound to the LAN and Tailscale. It serves the web page and the agent WebSocket.
- The agent ↔ Stream Deck connection is localhost-only, protected by a key file that only the user can read.
- Hub page users sign in with Dylan's OIDC provider (D46); members of `lockdown-admin` are admins (D49). Agents sign in the same way, then use a long-lived device token of their own (D47).
- The compose file (`compose.sample.yml` is the sample, D38) holds only connection details and secrets: MQTT URL and credentials, the Grafana URL and service-account token, and the HA URL and long-lived token.

## Grafana integration details
- **Webhook contact points**: one per hub chain, created by the hub (P5). Policies use `group_by: ['...']` so each alarm is its own group.
- **Policy tree** (provisioning API): the hub creates the ready-made routes on first start, and Dylan edits them in Grafana's UI. The hub reads the tree to learn each route's steps (P6).
- **Silences**: the hub creates one on All clear and removes it on Reopen.
- **Annotations**: the hub marks fired, acked and resolved on dashboards.
- **Active alerts** (`/api/alertmanager/grafana/api/v2/alerts`): the hub reconciles on startup and every 30 s, so a missed webhook never loses an alarm.
- **Metrics**: `/metrics` has only the hub heartbeat and alarm counts, scraped by VictoriaMetrics (D40). Presence isn't a hub metric: it comes from HA, and the agents' computer signals are published to HA over MQTT (D48).
- **Scope in the policy tree**: the hub's routes sit under one policy matching the Lockdown `severity` values (P15), so Dylan's other alert rules are untouched.

## Home Assistant integration details
- Through the **WebSocket API**: subscribe to `person.*` states (home/away), the iOS Companion Focus sensor (awake), and calendar entities. Work meetings come from a **Google Calendar through HA's Google Calendar integration** (D42); each person can have one calendar entity, which is `on` during an event. People are imported from HA's persons on first connect (P17). Call `notify.mobile_app_<device>` with `push.interruption-level: critical` (or `sound: {critical: 1, volume: 1.0}`) for Level 4+, and with actions `ACK` and `ACK_NOTE` (`behavior: textInput`). Listen for `mobile_app_notification_action` events.
- Through **MQTT discovery**: `sensor.lockdown_level` (highest active level), `sensor.lockdown_active_count`, `binary_sensor.lockdown_hub` (from the last-will), `switch.lockdown_drill_mode`.
- **Lights**: HA automations that Dylan edits in the GUI react to `sensor.lockdown_level`, e.g. Level 4 flashes amber and Level 5 sets everything solid red. Lights go back to their previous scene when resolved. The repo ships example automations and blueprints.
- **Hub offline**: an example HA automation on `binary_sensor.lockdown_hub` → off pushes straight to the admin's iPhone (P13).
