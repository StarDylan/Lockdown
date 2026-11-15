# Architecture

## Components

| Component | Tech | Runs on | Job |
|---|---|---|---|
| **Grafana** (existing) | — | Docker host | Alert rules, levels (`severity` label), quiet hours (mute timings on the Lockdown policy), silences |
| **lockdown-hub** | Rust (axum, tokio, sqlx/SQLite, rumqttc) | Docker host, same network as Grafana, HA and Mosquitto | Alarm state machine, escalation policies and personal notification rules, deliveries, acks and actions, history, hub web page, people and devices |
| **Mosquitto** (existing) | — | Docker host, internal network only | HA discovery entities, retained alarm state for light automations, hub last-will, alarms raised by HA automations (D62) |
| **Home Assistant** (existing) | — | Docker host | Inputs: sensor data (to Grafana), people's home/away, iOS Focus, calendars. Outputs: iPhone pushes (Companion app), lights |
| **Desktop agent** | Native Rust (tray-icon/muda, Slint) | Dylan's Mac, the household's Windows PC | Alerts, tray list, action sheets, presence reports, local socket for the Stream Deck |
| **Stream Deck plugin** | TypeScript (Elgato SDK) | Any computer with a Stream Deck | One status key (D56). Talks only to the local agent |

## Data flow

```
                       ┌────────────── Docker host (one compose network) ───────────────┐
 HA sensors ──▶ VictoriaMetrics ──▶ Grafana (13.0.2)                                     │
                       │                       │ webhook (fired / resolved, one contact point)
                       │                       ▼                                          │
                       │                lockdown-hub ◀──── HA WebSocket API ────▶ Home Assistant
                       │                 SQLite /data      (presence, Focus, calendars,    │  ├─ iPhone pushes
                       │                       │            notify, action events)         │  └─ lights (automations
                       │                       ├─── MQTT ───▶ Mosquitto ──▶ HA ────────────┘     read lockdown/state)
                       │                       │    (discovery, lockdown/state, last-will)
                       │                       ├─── Grafana API: the contact point and Lockdown policy (once),
                       │                       │    create/remove silences, annotations, read active alerts
                       └───────────────────────┼─────────────────────────────────────────────┘
                                               │ one port, LAN + tailnet only (HTTP page + agent WebSocket)
                              ┌────────────────┴────────────────┐
                        Desktop agent (Mac)               Desktop agent (Windows)
                              └─ localhost ─▶ Stream Deck plugin
```

### The life of one alarm
1. A Grafana rule fires. Urgent rules use a 10 s evaluation interval and no pending period.
2. Grafana's Lockdown policy matches the `severity` label and sends the webhook to the hub's one contact point.
   Alarms can also come from a Home Assistant automation over MQTT (`lockdown/alarms/raise`, D62) and from people's scripts through the hub's API (`POST /api/v1/alarms`, D61); from here on they're handled the same way.
3. The hub records the alarm (keyed by its labels, P16), works out its level, and reaches layer 1 of its escalation policy (the `policy` label, D55).
4. Each person reached starts their own notification rules for that level: pushes go through HA (critical alerts for E and P-high, with an Ack button), desktop alerts over the agent WebSocket. The hub waits for HA's answer to each push; if nobody could be told, it tries everyone (safety rule 5). Lights react to the retained `lockdown/state` on MQTT.
5. The hub runs everyone's later rules and the policy's later layers from its own timers. The first ack stops them all.
6. The alarm ends when Grafana (or the script, for an API alarm) sends `resolved` or someone presses **All clear**. All clear also creates a Grafana silence until the source recovers. Screens clear, the lights go back to how they were, and its alerts are removed from the phones of the people who were notified, without a new push (D53).

## Who owns what
Each kind of setting is edited in exactly one place.

| Owner | Owns |
|---|---|
| Grafana | Alarm rules, levels (`severity` label), quiet hours, silences |
| Hub | People, devices, escalation policies, notification rules, alarm state, actions and notes, delivery history, settings |
| Home Assistant | Sensor data and presence (inputs); iPhone delivery and light behaviour (outputs) |

## Network and security
- Mosquitto is on the internal Docker network only (D9).
- The hub publishes one port, bound to the LAN and Tailscale. It serves the web page and the agent WebSocket.
- The agent ↔ Stream Deck connection is localhost-only, protected by a key file that only the user can read.
- Hub page users sign in with Dylan's OIDC provider (D46); members of `lockdown-admin` are admins (D49). Agents sign in the same way, then use a long-lived device token of their own (D47).
- The compose file (`compose.sample.yml` is the sample, D38) holds only connection details and secrets: MQTT URL and credentials, the Grafana URL and service-account token, and the HA URL and long-lived token.

## Grafana integration details
- **One webhook contact point**, "Lockdown", created by the hub (P50).
- **Policy tree** (provisioning API): the hub puts one Lockdown policy near the top, once, matching the Lockdown `severity` values and sending to that contact point, with `group_by: ['...']` so each alarm is its own group. Dylan can add mute timings (quiet hours) to it in Grafana's UI. Who gets an alarm isn't in Grafana any more (D55).
- **Silences**: the hub creates one on All clear and removes it on Reopen.
- **Annotations**: the hub marks fired, acked and resolved on dashboards.
- **Active alerts** (`/api/alertmanager/grafana/api/v2/alerts`): the hub reconciles on startup and every 30 s, so a missed webhook never loses an alarm.
- **Metrics**: `/metrics` has only the hub heartbeat and alarm counts, scraped by VictoriaMetrics (D40). Presence isn't a hub metric: it comes from HA, and the agents' computer signals are published to HA over MQTT (D48).
- **Scope in the policy tree**: only alerts with a Lockdown `severity` match the Lockdown policy, so Dylan's other alert rules are untouched.

## Home Assistant integration details
- Through the **WebSocket API**: subscribe to `person.*` states (home/away), the iOS Companion Focus sensor (awake), and calendar entities. Work meetings come from a **Google Calendar through HA's Google Calendar integration** (D42); each person can have one calendar entity, which is `on` during an event. People are imported from HA's persons on first connect (P17). Call `notify.mobile_app_<device>` with `push.interruption-level: critical` (or `sound: {critical: 1, volume: 1.0}`) for E and P-high, and with the actions **Ack** and **Open** (D57: no "Ack with note"). Listen for `mobile_app_notification_action` events.
- Through **MQTT discovery**: `sensor.lockdown_level` (highest active level: 4 E, 3 P-high, 2 P-medium, 1 P-low, 0 none), `sensor.lockdown_active_count`, `binary_sensor.lockdown_hub` (from the last-will), `switch.lockdown_drill_mode`.
- **Alarms from HA** (D62): the *Lockdown alarm from a state* and *from a number* blueprints make automations that publish to `lockdown/alarms/raise` and `lockdown/alarms/resolve`. The payload is the API's JSON. The hub keeps a persistent MQTT session, so an alarm published while it restarts is delivered when it's back.
- **Lights**: HA automations that Dylan edits in the GUI react to `sensor.lockdown_level`, e.g. P-high flashes amber and E sets everything solid red. Lights go back to their previous scene when resolved. The repo ships example automations and blueprints.
- **Hub offline**: an example HA automation on `binary_sensor.lockdown_hub` → off pushes straight to the admin's iPhone (P13).
