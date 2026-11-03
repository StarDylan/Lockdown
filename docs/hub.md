# lockdown-hub

A single Rust binary in a Docker container (P1), with a `/data` volume for SQLite.

## Interfaces
| Interface | Direction | Purpose |
|---|---|---|
| `POST /hooks/grafana/<chain-slug>` | Grafana → hub | Webhook contact point for each chain: alarm fired or resolved, plus labels |
| Grafana HTTP API (service-account token) | hub → Grafana | Read the policy tree; provision chains as contact points and the ready-made routes; create and remove silences; annotations; list active alerts |
| HA WebSocket API (long-lived token) | hub ↔ HA | Every entity's state in (for presence and the People page's pickers); pushes out; notification-action events in (P7, D45) |
| MQTT | hub ↔ Mosquitto | Discovery entities, retained `lockdown/state`, last-will `lockdown/status`; the drill switch's commands come back on `lockdown/drill_mode/set` |
| `GET /ws/agent` | agent ↔ hub | One WebSocket per computer, with its device token as `Authorization: Bearer`. Down: Welcome, the alarm list (on connect, then whenever it changes), alerts, a ping every 30 s. Up: Hello (version, OS, Stream Deck), presence and "alarms showing" when they change, acks. Silent for 90 s counts as offline. Message types are in `crates/protocol` |
| `GET/POST /devices/link`, `POST /devices/token` | browser, agent → hub | Linking a computer (D47, P34) |
| `/` (server-rendered HTML + SSE) | browser | The hub web page, behind OIDC sign-in (D44, D46) |
| `GET /metrics` | VictoriaMetrics | Hub heartbeat and alarm counts (no presence, D48) |
| Drill | hub page | "Test alarm" at a chosen level, always labelled as a drill |
| `GET /healthz` | Docker | Health check (the image runs `lockdown-hub healthcheck`) |

Grafana's webhooks carry a bearer secret the hub generates and writes into each contact point; other callers get 401.

## Environment and commands
Only connection details and secrets (D7); every variable is listed in `install.md`: `LOCKDOWN_HUB_URL`, `LOCKDOWN_PUBLIC_URL`, `GRAFANA_URL`/`GRAFANA_TOKEN`, `HA_URL`/`HA_TOKEN`, `MQTT_URL` (+ `MQTT_USERNAME`/`MQTT_PASSWORD`), `OIDC_ISSUER`/`OIDC_CLIENT_ID`/`OIDC_CLIENT_SECRET`, `LOCKDOWN_ADMIN_GROUP`, `OIDC_GROUPS_CLAIM`, `TZ`, `LOCKDOWN_LISTEN`, `LOCKDOWN_DATA`, `RUST_LOG`. Anything not configured is logged and skipped, so the hub still starts.

| Command | Does |
|---|---|
| `lockdown-hub` / `lockdown-hub serve` | Runs the hub |
| `lockdown-hub healthcheck` | Exits 0 if `/healthz` answers (the image has no shell or curl) |

There's no API for people to call: everything is done on the hub page (D44).

## Hub web page (D33, D44)
Reachable on the LAN and tailnet, and usable on a phone (can be added to the iPhone home screen). Server-rendered with askama templates and a little plain JavaScript (P27); pages that show alarms reload themselves when alarm state changes (SSE on `/live`). Every time shown is 12-hour AM/PM.

| Page | What it does |
|---|---|
| **CODE RED** (every page) | While a Level 5 alarm is active: red top bar and frame, and a takeover with Acknowledge until you've acked it, then a slim red line until it's resolved (P33) |
| **Alarms** `/` | A compact list, one row per active alarm (level badge, title, how long, how many have acknowledged, state), grouped into *Needs attention* and *Acknowledged or quiet*, with a quick Acknowledge on wide screens. The whole row opens the alarm. Chips count alarms by level, plus "waiting" for chains holding an alarm |
| **Alarm** `/alarms/<id>` | Its own layout, so it never looks like the list: a breadcrumb, a header banded in the level's colour (striped for drills) with the title, state, started, route and step, next step due, acknowledgements and how it ends, and the action bar (sticky on phones). Below, the timeline (`alarm-lifecycle.md`) beside a panel with each person's ack, every delivery with its result, and the labels. iPhone pushes link here |
| **Confirmation sheet** `/alarms/<id>/<action>` | Under the alarm's header (breadcrumb *Alarms › alarm › action*), says exactly what will happen ("Step 2 (Whoever's home, due at 2:24 AM) is cancelled. Sam keeps getting repeats…"), takes a note (or the required reason for All clear, or the snooze length). Enter confirms, Esc cancels |
| **History** | Past alarms filtered by level, person and period, with time to ack, time to resolve, how each ended, and which alarms fire most often |
| **Chains** | The chain builder: audience, filter and device per target; add, remove and reorder fallbacks; what happens if nobody matches; a preview of who it would reach right now at a chosen level, `$person` and `$backup`. "Save and sync" updates the Grafana contact point. Duplicate, "Send a test" (a drill through this chain alone) and Delete (if no route uses it) |
| **Routes** | Each route's steps as read from Grafana (when, chain, repeat, quiet hours), plus the hub-side settings Grafana can't hold: raise the level at a step, and the ack timeout (P20) |
| **People** | Everyone, their phone's notify service, and what their Home Assistant entities say right now. The person page picks **any** HA entity for home, awake and in-a-meeting, and which states count as "yes", showing the entity's current state and the result as you type (D45). "Send a test push" |
| **Guide** `/guide` | How to make a Grafana alert rule that Lockdown picks up, following Grafana's new-rule form section by section, with a "More" drop-down under each step explaining what it's for. Fills in this hub's routes and people IDs, and ends with a worked example (the freezer) |
| **Settings** | Connection status for Home Assistant, MQTT and Grafana, and the last nightly backup; "Sync with Grafana now"; start a drill at any level and route; **Desktop computers**: every linked computer with its person, OS, agent version, whether it's online and in use and how many alarms it's showing, and Revoke (admins for any, people for their own) |
| **Audit log** | Who changed what, and when |

**Sign-in (D46, D49):** "Sign in" goes to Dylan's OIDC provider (authorization code flow with PKCE). Anyone the provider signs in may use the hub. The first time, the hub links the provider's account to a hub person: automatically when the account's username, name or email matches exactly one person nobody has signed in as, otherwise it asks "Which person are you?" (or adds them as a new person) (P28). Members of the provider's `lockdown-admin` group (`LOCKDOWN_ADMIN_GROUP`) are admins, re-read at every sign-in. Everyone can act on alarms; only admins can edit chains, routes, other people and settings, and people can edit their own presence entities. Sessions last a year (P29).

**Desktop agents (D47, P34):** the agent's Sign in opens `/devices/link` in the system browser. The person signs in to the page as usual (OIDC), checks the computer's name and presses *Link this computer*. The browser goes back to the agent's loopback port (`http://127.0.0.1:<port>/lockdown-callback`, never anywhere else) with a one-time code, good for 5 minutes, which the agent swaps for its own long-lived token at `/devices/token` with its PKCE verifier. Only the token's hash is stored in `devices`. A computer's id is its name as a slug (`Dylan's Mac` → `dylans_mac`). Revoking deletes the row and closes its WebSocket (close code 4000); it then gets 401 until someone links it again.

## SQLite schema (D34)
`crates/hub/migrations/`. Times are Unix milliseconds.

| Table | Key columns |
|---|---|
| `people` | id (matches the `person` label), name, ha_person_entity (the HA person it was imported from), ha_notify_service, ha_home_entity + home_states, ha_awake_entity + awake_states, ha_calendar_entity + meeting_states (any entity, and the comma-separated states that mean yes, D45), roles (from the OIDC group at sign-in), oidc_subject (the provider's `sub`, set at first sign-in) |
| `devices` | id (slug of the name), person_id, kind (`agent`), name, os, token_hash, paired_at, last_seen_at, version, has_stream_deck |
| `presence` | person_id, home, at_computer, awake, free, in_meeting, updated_at (current state; NULL = unknown) |
| `presence_log` | person_id, field, value, at (changes) |
| `chains` | id, slug, name, targets_json, if_nobody, grafana_contact_point_uid, synced_at, builtin |
| `route_settings` | route, ack_timeout_minutes, raises_json (`{"3": 5}`: step 3 raises to Level 5) (P20) |
| `alarms` | id, label_key (hash of the labels, P16), grafana_fingerprint, alertname, title, labels_json, annotations_json, level, original_level, route, kind, person, backup, depends, state (`triggered`/`acknowledged`/`resolved`), current_step, held (quiet for `depends`), waiting, is_drill, source_firing, repeat_interval_ms, fired_at, first_acked_at, resolved_at, resolved_by (`grafana`/`all_clear`/`event_ack`), silence_id |
| `alarm_acks` | alarm_id, person_id, acked_at, device_id (current per-person ack state; cleared by Mark as triggered) |
| `alarm_events` | id, alarm_id, at, actor_person_id (null if automatic), device_id, action (`triggered`, `step`, `ack`, `unack`, `snooze`, `escalate`, `raise`, `all_clear`, `reopen`, `note`, `resolved`, `rerouted`), reason, note, data_json |
| `deliveries` | id, alarm_id, person_id, device_id, channel (`phone`/`desktop`), step, level, kind (`push`/`desktop`/`repeat`/`test`; older rows may say `all_clear`), sent_at, outcome, error |
| `timers` | id, alarm_id, kind (`step`/`repeat`/`snooze_end`/`ack_timeout`/`follow`), step, due_at, data_json: the persisted escalation schedule |
| `sessions` | token_hash, person_id, created_at, expires_at (sign-in cookies; only the hash is stored) |
| `audit_log` | id, at, person_id, entity, entity_id, change_json |
| `settings` | key, value (includes the webhook secret) |

Migrations use `sqlx`.

## Backups and retention (P42)
Once a day, on the first check after 3 AM local time (`TZ`), or straight away on a fresh hub, the hub:

1. writes a consistent copy with `VACUUM INTO /data/backups/lockdown-YYYY-MM-DD.db` while it keeps running, keeping the newest 14 copies (a second run on the same day replaces that day's copy);
2. deletes resolved alarms older than 2 years with their timeline, acks and deliveries (unless the source still fires, P23), audit entries older than 2 years, presence history older than 90 days, and expired sign-in sessions.

Settings › Connections shows the last run ("Last backup Tue Nov 3, 3:04 AM · 14 kept in backups/ · 120 old rows removed") or what failed. Restoring is in `install.md`.

## Escalation engine (P6)
- On first firing (via webhook or reconciliation), the hub looks up the alarm's route in the policy tree it last read (every minute), falling back to the built-in ready-made routes: the steps with their delays (group wait), repeat intervals and contact points (chains). An alarm sent to a chain's contact point outside the Lockdown routes and without a `route` label uses just that chain.
- Step 1 runs at once; later steps and repeats are rows in `timers`, so they survive restarts.
- Grafana's later webhook calls for the same alarm only confirm it is still firing; they never cause duplicate deliveries. If one arrives for a step the hub should already have run, the hub runs it (backstop).
- Each step resolves its chain with the current presence, applies the safety rules (`routing.md`), and sends to every phone and computer not already alerted at that level. Repeats go to everyone alerted who hasn't acked.
- Follow: a presence change schedules a re-check after the 2-minute settle; if the value still holds, every unacked alarm's current step is resolved again and newly matching people get it.
