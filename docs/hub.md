# lockdown-hub

A single Rust binary in a Docker container (P1), with a `/data` volume for SQLite.

## Interfaces
| Interface | Direction | Purpose |
|---|---|---|
| `POST /hooks/grafana` | Grafana → hub | The one webhook contact point, "Lockdown": alarm fired or resolved, plus labels. The old `/hooks/grafana/<chain>` still works (P50) |
| Grafana HTTP API (service-account token) | hub → Grafana | Create the contact point; write the Lockdown policy once; create and remove silences; annotations; list active alerts |
| HA WebSocket API (long-lived token) | hub ↔ HA | Every entity's state in (for presence and the People page's pickers); pushes out; notification-action events in (P7, D45) |
| MQTT | hub ↔ Mosquitto | Discovery entities, retained `lockdown/state`, last-will `lockdown/status`; the drill switch's commands come back on `lockdown/drill_mode/set`. In: `lockdown/alarms/raise` and `lockdown/alarms/resolve` (D62), with the same JSON as `POST /api/v1/alarms`, published by the Home Assistant blueprints or any automation; what can't be read is reported on `lockdown/alarms/error`. Retained messages are ignored, and the hub's session is persistent so the broker holds alarms while the hub restarts |
| `GET /ws/agent` | agent ↔ hub | One WebSocket per computer, with its device token as `Authorization: Bearer`. Down: Welcome, the alarm list (on connect, then whenever it changes), alerts, a ping every 30 s. Up: Hello (version, OS, Stream Deck), presence and "alarms showing" when they change, acks. Silent for 90 s counts as offline. Message types are in `crates/protocol` |
| `GET/POST /devices/link`, `POST /devices/token` | browser, agent → hub | Linking a computer (D47, P34) |
| `/` (server-rendered HTML + SSE) | browser | The hub web page, behind OIDC sign-in (D44, D46) |
| `GET /metrics` | VictoriaMetrics | Hub heartbeat and alarm counts (no presence, D48) |
| Drill | hub page | "Test alarm" at a chosen level and escalation policy, always labelled as a drill |
| `/api/v1/…` | scripts → hub | The JSON API for people's own scripts (D60, P54), with a personal token as `Authorization: Bearer ldk_…`. `GET me`, `status`, `alarms` (`?resolved=true&limit=N`), `alarms/<id>` (with timeline), `policies`, `people`; `POST alarms` (raise a real alarm, or end one by title and key, D61, P55); `POST alarms/<id>/<ack\|all-clear\|unack\|snooze\|escalate\|reopen\|resolve>`; `PUT alarms/<id>/note`; `POST drills`. It can't change setup. Guide › API documents it |
| `GET /healthz` | Docker | Health check (the image runs `lockdown-hub healthcheck`) |

Grafana's webhooks carry a bearer secret the hub generates and writes into the contact point; other callers get 401.

## Environment and commands
Only connection details and secrets (D7); every variable is listed in `install.md`: `LOCKDOWN_HUB_URL`, `LOCKDOWN_PUBLIC_URL`, `GRAFANA_URL`/`GRAFANA_TOKEN`, `HA_URL`/`HA_TOKEN`, `MQTT_URL` (+ `MQTT_USERNAME`/`MQTT_PASSWORD`), `OIDC_ISSUER`/`OIDC_CLIENT_ID`/`OIDC_CLIENT_SECRET`, `LOCKDOWN_ADMIN_GROUP`, `OIDC_GROUPS_CLAIM`, `TZ`, `LOCKDOWN_LISTEN`, `LOCKDOWN_DATA`, `RUST_LOG`. Anything not configured is logged and skipped, so the hub still starts.

| Command | Does |
|---|---|
| `lockdown-hub` / `lockdown-hub serve` | Runs the hub |
| `lockdown-hub healthcheck` | Exits 0 if `/healthz` answers (the image has no shell or curl) |

Nothing needs an API call: everything is done on the hub page (D44). The JSON API (D60) is there for people's own scripts and shortcuts.

## Hub web page (D33, D44)
Reachable on the LAN and tailnet, and usable on a phone (can be added to the iPhone home screen). Server-rendered with askama templates and a little plain JavaScript (P27); pages that show alarms reload themselves when alarm state changes (SSE on `/live`). Every time shown is 12-hour AM/PM.

| Page | What it does |
|---|---|
| **Can't reach phones** (every page) | A red line at the top of every page while Home Assistant isn't connected or set up, since no push can be sent then |
| **CODE RED** (every page) | While an E alarm is active: red top bar and frame, and a takeover with Ack until you've acked it, then a slim red line until it's resolved (P33) |
| **Alarms** `/` | A compact list, one row per active alarm (level badge, title, how long, how many have acknowledged, state), grouped into *Needs attention* and *Acknowledged or quiet*, with a green Ack on every row, phones included, and a red **Nobody told** / **Sam not told** flag when notifications failed. The whole row opens the alarm. Badges count alarms by level |
| **Alarm** `/alarms/<id>` | Its own layout, so it never looks like the list: a breadcrumb, a header banded in the level's colour (striped for drills) with the level badge, title, state, started, escalation policy and layer, next layer due, acknowledgements and how it ends. The action bar (sticky on phones) has the main path, a big green **Ack** then **All clear** with its reason picker, and **More** for the rest (D58). After Ack or All clear, an **Undo** bar. Below, the alarm's **note** (double-click to edit, D57) and timeline (`alarm-lifecycle.md`), beside a panel with each person reached and their ack, every delivery with its result, and the labels. iPhone pushes link here. Under the title: the rule's **description**, and a red warning while someone reached **couldn't be told** (every notification to them failed), or nobody could; the People panel says why and the delivery list opens by itself |
| **Action sheet** `/alarms/<id>/<action>` | For the actions under More: says what will happen ("Layer 2 runs now and reaches Dylan and Sam"), with the snooze length where it applies. Enter confirms, Esc cancels |
| **History** | Past alarms filtered by level, person and period, with time to ack, time to resolve, how each ended, and which alarms fire most often |
| **Escalation** `/escalation` | Every escalation policy, its `policy=` label value and its layers. A policy's page edits its name and layers: who each layer notifies (everyone, admins, person on the alarm, their backup, named people) and how long to wait for an ack before the next. Admins edit; Household can't be deleted (D55) |
| **My rules** `/rules` | Your notification rules per level (E, P-high, P-medium, P-low): "after N minutes, push my phone / show on my computers", with Add and Remove. Admins can open anyone's from their person page |
| **People** | Everyone, their phone's notify service, and what their Home Assistant entities say right now. The person page picks **any** HA entity for home, awake and in-a-meeting, and which states count as "yes", showing the entity's current state and the result as you type (D45). "Send a test push" |
| **Guide** `/guide` | How to make a Grafana alert rule that Lockdown picks up, following Grafana's new-rule form section by section, with a "More" drop-down under each step explaining what it's for. Fills in this hub's escalation policies and people IDs, and ends with a worked example (the freezer). Its **Home Assistant** tab `/guide/home-assistant` makes an alarm from a blueprint in five steps (D62): import it, pick what to watch, name it and pick a level, pick who hears, save. Its **API** tab `/guide/api` makes and revokes your API tokens (admins see everyone's) and walks through the API in six steps with this hub's address filled in: a token, `me`, `status`, ack and All clear, a drill, raising a real alarm; then every endpoint and field, errors, an iPhone Shortcut and a shell script (D60) |
| **Settings** | Connection status for Home Assistant, MQTT and Grafana, and the last nightly backup; "Sync with Grafana now"; start a drill at any level and escalation policy; **Desktop computers**: every linked computer with its person, OS, agent version, whether it's online and in use and how many alarms it's showing, and Revoke (admins for any, people for their own) |
| **Audit log** | Who changed what, and when |

**Sign-in (D46, D49):** "Sign in" goes to Dylan's OIDC provider (authorization code flow with PKCE). Anyone the provider signs in may use the hub. The first time, the hub links the provider's account to a hub person: automatically when the account's username, name or email matches exactly one person nobody has signed in as, otherwise it asks "Which person are you?" (or adds them as a new person) (P28). Members of the provider's `lockdown-admin` group (`LOCKDOWN_ADMIN_GROUP`) are admins, re-read at every sign-in. Everyone can act on alarms and edit their own rules and presence entities; only admins can edit escalation policies, other people and settings. Sessions last a year (P29).

**Desktop agents (D47, P34):** the agent's Sign in opens `/devices/link` in the system browser. The person signs in to the page as usual (OIDC), checks the computer's name and presses *Link this computer*. The browser goes back to the agent's loopback port (`http://127.0.0.1:<port>/lockdown-callback`, never anywhere else) with a one-time code, good for 5 minutes, which the agent swaps for its own long-lived token at `/devices/token` with its PKCE verifier. Only the token's hash is stored in `devices`. A computer's id is its name as a slug (`Dylan's Mac` → `dylans_mac`). Revoking deletes the row and closes its WebSocket (close code 4000); it then gets 401 until someone links it again.

## SQLite schema (D34)
`crates/hub/migrations/`. Times are Unix milliseconds.

| Table | Key columns |
|---|---|
| `people` | id (matches the `person` label), name, ha_person_entity (the HA person it was imported from), ha_notify_service, ha_home_entity + home_states, ha_awake_entity + awake_states, ha_calendar_entity + meeting_states (any entity, and the comma-separated states that mean yes, D45), roles (from the OIDC group at sign-in), oidc_subject (the provider's `sub`, set at first sign-in) |
| `devices` | id (slug of the name), person_id, kind (`agent`), name, os, token_hash, paired_at, last_seen_at, version, has_stream_deck |
| `presence` | person_id, home, at_computer, awake, free, in_meeting, updated_at (current state; NULL = unknown) |
| `presence_log` | person_id, field, value, at (changes) |
| `escalation_policies` | id, slug (the `policy` label value), name, layers_json (`[{"targets": [...], "after_minutes": 10}, ...]`), builtin |
| `notification_rules` | id, person_id, level (1 P-low … 4 E), delay_minutes, channel (`phone`/`desktop`). `people.rules_seeded` says the defaults were written (P49) |
| `alarms` | id, label_key (hash of the labels, P16), grafana_fingerprint, alertname, title, labels_json, annotations_json, level (1 P-low … 4 E), original_level, policy, kind, person, backup, depends, state (`triggered`/`acknowledged`/`resolved`), current_layer, held (quiet for `depends`), is_drill, source_firing, fired_at, first_acked_at, resolved_at, resolved_by (`grafana`/`all_clear`/`event_ack`/`api`), silence_id, note (the one shared note, D57) |
| `alarm_people` | alarm_id, person_id, layer, reached_at: everyone the alarm's layers have reached, so each person's rules start once |
| `alarm_acks` | alarm_id, person_id, acked_at, device_id (current per-person ack state; cleared by Mark as triggered) |
| `alarm_events` | id, alarm_id, at, actor_person_id (null if automatic), device_id, action (`triggered`, `layer`, `ack`, `unack`, `snooze`, `escalate`, `all_clear`, `reopen`, `note` (with the note's new text), `resolved`, `no_rules`, `source` (raised or ended by a script, an automation or a drill), `notice` (an unknown level or policy), `undelivered` and `last_resort` (safety rule 5); older rows may say `step`, `raise`, `rerouted`), reason, note, data_json |
| `deliveries` | id, alarm_id, person_id, device_id, channel (`phone`/`desktop`), layer, level, kind (`push` (first phone push), `repeat` (a later one), `desktop`, `test`), sent_at, outcome, error |
| `timers` | id, alarm_id, kind (`layer`/`rule`/`snooze_end`/`retry`), step (the layer), due_at, data_json (a rule's person and channel): the persisted schedule |
| `api_tokens` | id, person_id, name, token_hash, created_at, last_used_at (D60; only the hash is stored) |
| `sessions` | token_hash, person_id, created_at, expires_at (sign-in cookies; only the hash is stored) |
| `audit_log` | id, at, person_id, entity, entity_id, change_json |
| `settings` | key, value (includes the webhook secret) |

Migrations use `sqlx`.

## Backups and retention (P42)
Once a day, on the first check after 3 AM local time (`TZ`), or straight away on a fresh hub, the hub:

1. writes a consistent copy with `VACUUM INTO /data/backups/lockdown-YYYY-MM-DD.db` while it keeps running, keeping the newest 14 copies (a second run on the same day replaces that day's copy);
2. deletes resolved alarms older than 2 years with their timeline, acks and deliveries (unless the source still fires, P23), audit entries older than 2 years, presence history older than 90 days, and expired sign-in sessions.

Settings › Connections shows the last run ("Last backup Tue Nov 3, 3:04 AM · 14 kept in backups/ · 120 old rows removed") or what failed. Restoring is in `install.md`.

## Escalation engine (D55)
- On first firing (by webhook or reconciliation) the hub records the alarm and looks up its escalation policy (the `policy` label, else the old `route` label, else Household; an unknown one is Household).
- Layer 1 is reached at once; later layers are rows in `timers`, so they survive restarts.
- Reaching a person (once per alarm, `alarm_people`) starts their notification rules for the alarm's level: rules due now are sent, the rest become `rule` timers. A layer that reaches nobody reaches everyone.
- A rule timer sends only while the alarm is still triggered and not held. "Show on my computers" sends to every computer of theirs that's online, or records "no computer online".
- The first ack cancels every `layer` and `rule` timer. Mark as triggered and the end of a snooze start everyone's rules again and reschedule later layers from now.
- Grafana's later webhook calls for the same alarm only confirm it's still firing; they never cause duplicate deliveries.
- A push is "sent" only when Home Assistant accepts the service call; the hub waits up to 8 s for its answer. If every notification an alarm has sent failed and no rule is still to come, the hub tries every person's phone and computers, then again every minute for 30 minutes (`retry` timers), until one gets through or someone acknowledges (safety rule 5, P56). Only the first round of failures is written to `deliveries`.
- An alarm raised over MQTT (D62) is an API alarm with `lockdown_source=mqtt`. It's never refused for an unknown level, policy or person: it falls back to P-medium and Household, and a `notice` on its timeline says so. A Grafana rule with an unknown `policy` gets the same notice.
- An alarm raised through the API (D61, P55) takes the same path, with labels made from its fields plus `lockdown_source=api`. Its script plays Grafana's part: repeating the same title and key only confirms it, and `resolved` is the source recovering. Reconciliation skips it and All clear makes no Grafana silence.
