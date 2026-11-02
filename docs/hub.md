# lockdown-hub

A single Rust binary in a Docker container (P1), with a `/data` volume for SQLite.

## Interfaces
| Interface | Direction | Purpose |
|---|---|---|
| `POST /hooks/grafana/<chain-slug>` | Grafana → hub | Webhook contact point for each chain: alarm fired or resolved, plus labels |
| Grafana HTTP API (service-account token) | hub → Grafana | Read the policy tree; provision chains as contact points and the ready-made routes; create and remove silences; annotations; list active alerts |
| HA WebSocket API (long-lived token) | hub ↔ HA | Presence, Focus and calendars in; pushes out; notification-action events in (P7) |
| MQTT | hub ↔ Mosquitto | Discovery entities, retained `lockdown/state`, last-will `lockdown/status`; the drill switch's commands come back on `lockdown/drill_mode/set` |
| `GET /ws/agent` | agent ↔ hub | One WebSocket per computer: alarms and actions pushed down; presence changes and actions sent up (Phase 3; message types are in `crates/protocol`) |
| `/` (HTML + htmx + SSE) | browser | The hub web page |
| `GET /metrics` | scraper | Presence and hub health for Grafana rules |
| Drill | hub page | "Test alarm" at a chosen level, always labelled as a drill |
| `GET /healthz` | Docker | Health check (the image runs `lockdown-hub healthcheck`) |
| `/api/…` (admin token) | scripts, until Phase 2 | Phase 1 API, below (P19) |

Grafana's webhooks carry a bearer secret the hub generates and writes into each contact point; other callers get 401.

## Environment and commands
Only connection details and secrets (D7); every variable is listed in `install.md`: `LOCKDOWN_HUB_URL`, `LOCKDOWN_PUBLIC_URL`, `GRAFANA_URL`/`GRAFANA_TOKEN`, `HA_URL`/`HA_TOKEN`, `MQTT_URL` (+ `MQTT_USERNAME`/`MQTT_PASSWORD`), `TZ`, `LOCKDOWN_LISTEN`, `LOCKDOWN_DATA`, `RUST_LOG`. Anything not configured is logged and skipped, so the hub still starts.

| Command | Does |
|---|---|
| `lockdown-hub` / `lockdown-hub serve` | Runs the hub |
| `lockdown-hub token` | Prints the Phase 1 API token |
| `lockdown-hub healthcheck` | Exits 0 if `/healthz` answers (the image has no shell or curl) |

## Phase 1 API (P19)
Every call needs `Authorization: Bearer <token>`. Phase 2's sign-in replaces the token.

| Call | Does |
|---|---|
| `GET /api/alarms` | Active and recent alarms |
| `GET /api/alarms/<id>` | One alarm with its acks, timeline events and deliveries |
| `POST /api/alarms/<id>/actions` | `{"person": "sam", "action": "ack", "note": "…"}`. Actions: `ack`, `unack`, `snooze` (`until`, Unix ms), `escalate_now`, `all_clear` (`reason`: `Fixed`, `FalseAlarm`, `PlannedWork`, `Duplicate`, `Other`; `details`), `reopen`, `note` |
| `POST /api/drill` | `{"level": "critical", "route": "household"}` |
| `GET /api/people`, `PUT /api/people/<id>` | People with their current presence; create or change one |
| `GET /api/chains`, `PUT /api/chains/<slug>` | Chains; save one and sync its Grafana contact point |
| `POST /api/chains/<slug>/preview` | Who the chain would reach right now: `{"level": "warning", "person": "dylan"}` |
| `POST /api/sync` | Sync contact points, re-read the policy tree and reconcile now |

The read-only page at `/` lists active and recent alarms, and `/alarms/<id>` (the link in every push) shows the timeline.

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

## SQLite schema (D34)
`crates/hub/migrations/`. Times are Unix milliseconds.

| Table | Key columns |
|---|---|
| `people` | id (matches the `person` label), name, ha_person_entity, ha_notify_service, ha_awake_entity (on = a Focus is on), ha_calendar_entity (on = in a meeting), roles, password_hash |
| `devices` | id, person_id, kind (`agent`), name, os, token_hash, paired_at, last_seen_at, version, has_stream_deck |
| `presence` | person_id, home, at_computer, awake, free, in_meeting, mic_active, updated_at (current state; NULL = unknown) |
| `presence_log` | person_id, field, value, at (changes) |
| `chains` | id, slug, name, targets_json, if_nobody, grafana_contact_point_uid, synced_at, builtin |
| `route_settings` | route, ack_timeout_minutes, raises_json (`{"3": 4}`: step 3 raises to Level 4) (P20) |
| `alarms` | id, label_key (hash of the labels, P16), grafana_fingerprint, alertname, title, labels_json, annotations_json, level, original_level, route, kind, person, backup, depends, state (`triggered`/`acknowledged`/`resolved`), current_step, held (quiet for `depends`), waiting, is_drill, source_firing, repeat_interval_ms, fired_at, first_acked_at, resolved_at, resolved_by (`grafana`/`all_clear`/`event_ack`), silence_id |
| `alarm_acks` | alarm_id, person_id, acked_at, device_id (current per-person ack state; cleared by Mark as triggered) |
| `alarm_events` | id, alarm_id, at, actor_person_id (null if automatic), device_id, action (`triggered`, `step`, `ack`, `unack`, `snooze`, `escalate`, `raise`, `all_clear`, `reopen`, `note`, `resolved`, `rerouted`), reason, note, data_json |
| `deliveries` | id, alarm_id, person_id, device_id, channel (`phone`/`desktop`), step, level, kind (`push`/`desktop`/`repeat`/`all_clear`), sent_at, outcome, error |
| `timers` | id, alarm_id, kind (`step`/`repeat`/`snooze_end`/`ack_timeout`/`follow`), step, due_at, data_json: the persisted escalation schedule |
| `audit_log` | id, at, person_id, entity, entity_id, change_json |
| `settings` | key, value (includes the webhook secret and API token) |

Migrations use `sqlx`. A nightly `VACUUM INTO` writes a backup copy into `/data/backups`, and retention pruning runs daily (both Phase 5).

## Escalation engine (P6)
- On first firing (via webhook or reconciliation), the hub looks up the alarm's route in the policy tree it last read (every minute), falling back to the built-in ready-made routes: the steps with their delays (group wait), repeat intervals and contact points (chains). An alarm sent to a chain's contact point outside the Lockdown routes and without a `route` label uses just that chain.
- Step 1 runs at once; later steps and repeats are rows in `timers`, so they survive restarts.
- Grafana's later webhook calls for the same alarm only confirm it is still firing; they never cause duplicate deliveries. If one arrives for a step the hub should already have run, the hub runs it (backstop).
- Each step resolves its chain with the current presence, applies the safety rules (`routing.md`), and sends to every phone and computer not already alerted at that level. Repeats go to everyone alerted who hasn't acked.
- Follow: a presence change schedules a re-check after the 2-minute settle; if the value still holds, every unacked alarm's current step is resolved again and newly matching people get it.
