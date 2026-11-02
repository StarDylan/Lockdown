# lockdown-hub

A single Rust binary in a Docker container (P1), with a `/data` volume for SQLite.

## Interfaces
| Interface | Direction | Purpose |
|---|---|---|
| `POST /hooks/grafana/<chain-slug>` | Grafana → hub | Webhook contact point for each chain: alarm fired or resolved, plus labels |
| Grafana HTTP API (service-account token) | hub → Grafana | Read the policy tree; provision chains as contact points and the ready-made routes; create and remove silences; annotations; list active alerts |
| HA WebSocket API (long-lived token) | hub ↔ HA | Presence, Focus and calendars in; pushes out; notification-action events in (P7) |
| MQTT | hub → Mosquitto | Discovery entities, retained `lockdown/state`, last-will `lockdown/status` |
| `GET /ws/agent` | agent ↔ hub | One WebSocket per computer: alarms and actions pushed down; presence changes and actions sent up |
| `/` (HTML + htmx + SSE) | browser | The hub web page |
| `GET /metrics` | scraper | Presence and hub health for Grafana rules |
| Drill | hub page | "Test alarm" at a chosen level, always labelled as a drill |

## Hub web page (D33)
Reachable on the LAN and tailnet, and usable on a phone (can be added to the iPhone home screen). Server-rendered, with live updates.

| Page | What it does |
|---|---|
| **Alarms** | Active alarms with live updates: level, route and current step, ack status per person, how long it's been active, action buttons (opening confirmation sheets). Summary chips by level, plus "waiting" for chains that are holding an alarm |
| **Alarm detail** | Full timeline (`alarm-lifecycle.md`), every delivery, and notes |
| **History** | Past alarms, filterable by alarm, person and level. Time to ack, time to resolve, and which alarms fire most often |
| **Chains** | The **chain builder**: dropdowns for audience, presence filter and channel; add or reorder fallbacks; choose what happens if nobody matches. A **live preview of who it would reach right now**. "Save and sync" creates or updates the Grafana contact point. "Send a test". "Duplicate" |
| **People** | Name, HA person entity, iPhone notify service, roles (admin/member), login |
| **Devices** | Paired agents: owner, last seen, version, whether a Stream Deck is attached. Generate a pairing code; revoke a device |
| **Audit log** | Who changed what, and when |
| **Settings** | History retention (1 year by default), presence thresholds, drill |

Sign-in (P11): a password per person with "remember this device". Everyone can act on alarms; only admins can edit chains, people, devices and settings.

## SQLite schema (D34), first draft
| Table | Key columns |
|---|---|
| `people` | id, name, ha_person_entity, ha_notify_service, roles, password_hash |
| `devices` | id, person_id, kind (`agent`), name, os, token_hash, paired_at, last_seen_at, version, has_stream_deck |
| `presence` | person_id, home, at_computer, awake, free, updated_at (current state) |
| `presence_log` | person_id, field, value, at (changes) |
| `chains` | id, slug, name, targets_json, if_nobody, grafana_contact_point_uid, synced_at, builtin |
| `alarms` | id, grafana_fingerprint, alertname, labels_json, level, route, kind, state (`triggered`/`acknowledged`/`resolved`), current_step, is_drill, fired_at, first_acked_at, resolved_at, resolved_by (`grafana`/`all_clear`/`event_ack`), silence_id |
| `alarm_acks` | alarm_id, person_id, acked_at, device_id (current per-person ack state; cleared by Mark as triggered) |
| `alarm_events` | id, alarm_id, at, actor_person_id (null if automatic), device_id, action (`triggered`, `step`, `ack`, `unack`, `snooze`, `escalate`, `raise`, `all_clear`, `reopen`, `note`, `resolved`, `ack_timeout`, `rerouted`), reason, note, data_json |
| `deliveries` | id, alarm_id, person_id, device_id, channel, step, kind (`push`/`desktop`/`repeat`), sent_at, outcome, error |
| `audit_log` | id, at, person_id, entity, entity_id, change_json |
| `settings` | key, value |

Migrations use `sqlx`. A nightly `VACUUM INTO` writes a backup copy into `/data/backups`. Retention pruning runs daily.

## Escalation engine (P6), to validate in Phase 1
- On first firing (via webhook or reconciliation), look up the alarm's route in the cached policy tree: the steps with their delays, repeat intervals and contact points (chains).
- Schedule step timers and repeats in the hub. Persist the schedule so it survives restarts.
- Grafana's later webhook calls for the same alarm only confirm it is still firing; they never cause duplicate deliveries.
- Apply the safety rules (`routing.md`) before every delivery.
