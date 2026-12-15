# Home Assistant integration

A custom integration, `lockdown`, installed with HACS (V9). It replaces v1's blueprints, MQTT topics and the hub's long-lived HA token (V10). The code is in `custom_components/lockdown/`, the hub's side in `crates/hub/src/ha/`.

## Setup (all in GUIs)

1. On the hub, **Integrations › Home Assistant › Connect Home Assistant** shows a one-time **connection token** (`ldha_setup_…`), valid for an hour. Only admins can do this. If HA is already connected, the button says **New connection token**, and using the new token replaces the old connection.
2. Install **Lockdown** from HACS: **⋮ › Custom repositories**, add `https://github.com/StarDylan/Lockdown` with the type *Integration*, download it and restart HA. The integration lives at `custom_components/lockdown/` in the repository root, with `hacs.json`, because HACS looks there.
3. In HA, **Settings › Devices & services › Add integration › Lockdown**. Enter the hub's address, e.g. `http://lockdown-hub:8080`, and paste the token. The integration calls `POST /api/v2/ha/connect` with `{"token": "…"}`, gets back a long-lived token (`ldha_…`), and stores that in HA's config entry. The hub keeps only its SHA-256 (V20).
4. The hub page shows **Connected**, with HA's version, the integration's version, and how many phones, other notify services, scripts and presence entities HA reported.

**Disconnect** on the hub page forgets the long-lived token and drops the connection. HA then finds its token refused, and asks for a new connection token (a *reauth*) under **Settings › Devices & services**.

## Connection

The integration keeps one WebSocket open to the hub at `GET /api/v2/ha/ws`, with `Authorization: Bearer <long-lived token>`, and reconnects with backoff (1 s, doubling to a minute). HA always starts the connection (V19). A new connection replaces an older one. The messages are JSON, with a `type` field:

| Direction | Message | Purpose |
|---|---|---|
| HA → hub | `hello` (`ha_version`, `version`) | Start |
| HA → hub | `catalog` (`notify`, `scripts` and `entities`: lists of `{id, name}`; notify services also have `mobile`, true for `notify.mobile_app_*`) | Lets the hub list contact methods and presence entities. Sent at start, and a couple of seconds after a notify service or script, or a presence entity, appears or goes away. Presence entities are those of `person`, `device_tracker`, `binary_sensor`, `input_boolean`, `input_select`, `calendar` and `schedule` |
| hub → HA | `watch` (`entities`) | The presence entities the hub needs. HA sends their states now and on every change. Sent on connect and when someone saves their Presence tab |
| HA → hub | `states` (`states`: entity ID → state) | Presence |
| hub → HA | `call` (`id`, `service` such as `notify.mobile_app_x` or `script.turn_on`, `data`) | One delivery |
| HA → hub | `call_result` (`id`, `ok`, `error`) | The delivery's result, for the timeline. HA's own error text is passed on |
| HA → hub | `action` (`id`, `data`: the action's fields plus `action`, and `context` when an automation called it) | From the `lockdown.*` actions |
| hub → HA | `action_result` (`id`, `ok`, then `answer`, the trigger API's answer, or `error`, a sentence) | The action's result, raised as an error in HA when it failed |
| HA → hub | `push_action` (`action`, `device`) | An iPhone notification's Acknowledge button was pressed. `device` is the phone's `sourceDeviceID` |
| hub → HA | `snapshot` (open incidents and per-service status; see Entities) | For the entities. Sent on connect and after every change |
| hub → HA | `incident` (`event` and the incident's fields) | For `event.lockdown_incident` |
| both | `ping` / `pong` | Keepalive every 30 s. The hub drops a connection it hasn't heard from in 90 s |

If HA is disconnected, deliveries to HA contact methods are recorded at once as **not connected**, with "Home Assistant isn't connected", and presence signals are unknown. A call HA doesn't answer within 15 seconds fails.

## Notifications sent through HA

**Push** (`notify.mobile_app_*`), for iOS:

```yaml
message: "Freezer above -10 °F"
title: "Emergency · Appliances · #1041"
data:
  tag: lockdown-1041               # clears it later
  group: lockdown
  url: http://lockdown.lan:8080/incidents/1041
  push:
    interruption-level: critical   # or time-sensitive, passive
    sound: { name: default, critical: 1, volume: 1.0 }   # critical only
  actions:
    - { action: LOCKDOWN_ACK_1041_7, title: Acknowledge }
    - { action: URI, title: Open, uri: http://lockdown.lan:8080/incidents/1041 }
```

The Acknowledge action names the incident (1041) and the contact method (7), so the hub knows whose phone it was and records the acknowledgement as that person (V30). Older actions without the contact method fall back to the phone's `sourceDeviceID` (`notify.mobile_app_<device>`). The integration listens for `mobile_app_notification_action` events whose action starts with `LOCKDOWN_ACK_` and passes them on as a `push_action`.

When the incident is acknowledged or resolved, the hub sends `message: clear_notification` with the same tag to every phone it reached.

**Notify**: `message` and `title` only. A notify service isn't told when the incident is acknowledged or resolved (V31).

**A Resolved rule** (V59) sends its own message once the incident has resolved: a push with `title: "Resolved · Appliances · #1041"`, the same tag, the rule's interruption level (passive for quiet) and only the Open action; a notify service gets the same title; and a script runs with `event: resolved_notice`.

**Script**: `script.turn_on` with `entity_id` and `variables` holding `incident`, `number`, `title`, `urgency`, `service`, `url` and `event` (`triggered`, `acknowledged`, `resolved`, or `resolved_notice` when a Resolved rule runs it). A script that was run for an incident runs again when it's acknowledged and when it's resolved, so it can put the lights back.

## Actions in Home Assistant

| Action | Fields |
|---|---|
| `lockdown.trigger` | `service` (a Lockdown service's name or ID; required), `title` (required), `dedup`, `urgency` (`emergency`, `urgent` or `low`), `severity`, `details`, `links`, `source` |
| `lockdown.acknowledge` | `service` and `dedup`; or `incident` (number) |
| `lockdown.resolve` | `service` and `dedup`; or `incident` (number) |

Each returns the trigger API's answer as an action response (`incident`, `incident_url`, `result` and so on), and fails with the hub's sentence when something's wrong, e.g. *Lockdown: there's no Lockdown service called "Garage"*.

They use the service's **Home Assistant** integration, which the hub creates the first time it's needed, so incidents from HA show the HA icon. When an automation calls `lockdown.trigger` without a `source`, the automation's name is sent as the source, so the timeline names it. An incident acknowledged or resolved by number is recorded as done by Home Assistant.

## Entities

All belong to one **Lockdown** device.

| Entity | State | Attributes |
|---|---|---|
| `sensor.lockdown_open_incidents` | number of open incidents | `triggered`, `acknowledged`, and a list of incidents (number, title, service, status, urgency, url) |
| `sensor.lockdown_highest_urgency` | `none`, `low`, `urgent` or `emergency` (counting only triggered incidents) | `incident` (number of the worst one) |
| `binary_sensor.lockdown_emergency_triggered` | on while an emergency is triggered | |
| `binary_sensor.lockdown_<service>` | on while the service has a triggered incident; one appears for each service the hub reports, and is removed when the service is deleted (V57) | `incident`, `urgency` |
| `event.lockdown_incident` | fires `triggered`, `acknowledged`, `escalated` or `resolved` | number, title, service, status, urgency, url |
| `binary_sensor.lockdown_connected` | on while connected to the hub | |

While HA isn't connected, the other entities are unavailable.

Lights can work two ways:

- Per person, through a **Script** contact method in their rules.
- For the whole house, through an automation on `binary_sensor.lockdown_high_urgency_triggered` or `event.lockdown_incident`.

## Presence

Each person's **Presence** tab on the hub picks an entity for **home**, **awake** and **in a meeting**, from the entities HA reported (or typed), and the states that count as yes. Left empty, those default to `home` for `person` and `device_tracker` entities, and `on` for the rest. A state of `unknown` or `unavailable`, an entity HA hasn't reported, or HA being disconnected all make the signal unknown, so rules that depend on it run anyway and the timeline says so. **At a computer** comes from the desktop agents (`clients.md`).

## Testing

- **The hub's side** (`crates/hub/src/ha/tests/`): a fake HA connection that answers calls. It covers the phase's story: `lockdown.trigger` from HA, a critical push to Dylan's iPhone, and its Acknowledge button acknowledging as Dylan and clearing the push. It also covers deliveries when HA is away or refuses, presence, the snapshot and incident events, action errors, the connection token, and each kind's call. Page tests are in `web/tests/phase3.rs`.
- **The integration** (`tests/lockdown_ha/`): `pytest-homeassistant-custom-component` against a fake hub WebSocket. It covers the config flow and reauth, hello and the catalog, deliveries, watched states, the Acknowledge button, actions (including an automation named as the source), the entities, and reconnecting. Its dependencies and ruff are pinned in `tests/lockdown_ha/pyproject.toml` and `uv.lock`. Run it with `cd tests/lockdown_ha && uv run --locked pytest` (building `lru-dict` needs a C compiler). From the root, `uv run --project tests/lockdown_ha ruff format --check` and `uv run --project tests/lockdown_ha ruff check` (settings in `ruff.toml`) lint it. CI is `.woodpecker/homeassistant.yaml`.
