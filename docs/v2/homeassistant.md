# Home Assistant integration (v2)

A custom integration, `lockdown`, installed with HACS (V9). It replaces v1's blueprints, MQTT topics and the hub's long-lived HA token (V10).

## Setup (all in GUIs)

1. On the hub, **Integrations › Home Assistant › Connect** shows a one-time **connection token**. Only admins can do this.
2. Install **Lockdown** from HACS: add this repository as a custom repository, type *Integration*. The integration lives at `custom_components/lockdown/` in the repository root, with `hacs.json`, because HACS looks there.
3. In HA, **Settings › Devices & services › Add integration › Lockdown**. Enter the hub URL, e.g. `http://lockdown-hub:8080`, and paste the token. The integration swaps it for a long-lived one and stores it in HA's config entry.
4. The hub page shows **Connected**, with HA's version and the number of notify services and scripts it found.

## Connection

The integration keeps one WebSocket open to the hub at `GET /api/v2/ha/ws`, and reconnects with backoff. HA always starts the connection (V19). The messages are JSON, with a `type` field:

| Direction | Message | Purpose |
|---|---|---|
| HA → hub | `hello` (HA version, integration version) | Start |
| HA → hub | `catalog` (notify services with friendly names, scripts with names and fields, `person.*` entities) | Lets the hub list contact methods and presence entities. Sent at start and whenever services or scripts change |
| hub → HA | `watch` (entity IDs) | The presence entities the hub needs. HA sends their states now and on every change |
| HA → hub | `states` (entity ID → state) | Presence |
| hub → HA | `call` (id, `notify.x` or `script.y`, data) | One delivery |
| HA → hub | `call_result` (id, ok or error text) | The delivery's result, for the timeline |
| HA → hub | `action` (`trigger`, `acknowledge` or `resolve` with the API fields and `service`) | From the `lockdown.*` actions |
| HA → hub | `push_action` (`ACK` or `OPEN`, incident number, notify service) | An iPhone notification button was pressed |
| hub → HA | `snapshot` (open incidents, per-service status) | For the entities. Sent on connect and on every change |
| both | `ping` / `pong` | Keepalive every 30 s |

If HA is disconnected, deliveries to HA contact methods fail at once with "Home Assistant isn't connected", and the timeline shows that.

## Notifications sent through HA

**Push** (`notify.mobile_app_*`), for iOS:

```yaml
message: "Freezer temperature is 2.1 °F"
title: "P2 · Appliances · #1041"
data:
  tag: lockdown-1041               # clears it later
  group: lockdown
  url: http://lockdown.lan:8080/incidents/1041
  push:
    interruption-level: critical   # or time-sensitive, passive
    sound: { name: default, critical: 1, volume: 1.0 }   # critical only
  actions:
    - { action: LOCKDOWN_ACK_1041, title: Acknowledge }
    - { action: URI, title: Open, uri: http://lockdown.lan:8080/incidents/1041 }
```

When the incident is acknowledged or resolved, the hub sends `message: clear_notification` with the same tag. The integration listens for `mobile_app_notification_action` events whose action starts with `LOCKDOWN_ACK_`, and passes them on as a `push_action`. The hub knows whose phone it was from the notify service.

**Notify**: `message` and `title` only.

**Script**: `script.turn_on` with `variables` holding the fields listed in `notifications.md`.

## Actions in Home Assistant

| Action | Fields |
|---|---|
| `lockdown.trigger` | `service` (a Lockdown service's name or ID; required), `title` (required), `dedup`, `urgency`, `priority`, `severity`, `details`, `links` |
| `lockdown.acknowledge` | `service`, `dedup`; or `incident` (number) |
| `lockdown.resolve` | `service`, `dedup`; or `incident` (number) |

These use the service's **Home Assistant** integration, which the hub creates the first time it's needed. So incidents from HA show the HA icon, and their timeline names the automation if HA passed a `context`.

## Entities

| Entity | State | Attributes |
|---|---|---|
| `sensor.lockdown_open_incidents` | number of open incidents | `triggered`, `acknowledged`, and a list of incidents (number, title, service, status, urgency, priority, drill, url) |
| `sensor.lockdown_highest_urgency` | `none`, `low` or `high` (counting only triggered incidents) | `incident` (number of the worst one) |
| `binary_sensor.lockdown_high_urgency_triggered` | on while a high-urgency incident is triggered | |
| `binary_sensor.lockdown_<service>` | on while the service has a triggered incident | `incident`, `urgency`, `priority` |
| `event.lockdown_incident` | fires `triggered`, `acknowledged`, `escalated` or `resolved` | number, title, service, urgency, priority, drill, url |
| `binary_sensor.lockdown_connected` | on while connected to the hub | |

Lights can work two ways:

- Per person, through a **Script** contact method in their rules.
- For the whole house, through an automation on `binary_sensor.lockdown_high_urgency_triggered` or `event.lockdown_incident`.

## Testing

The integration is tested with `pytest-homeassistant-custom-component` against a fake hub WebSocket, in a separate CI pipeline (phase 3). The hub side is tested in Rust with a fake HA connection.
