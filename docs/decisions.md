# Decision log

Lockdown was first built as v1, around Grafana, MQTT and fixed alarm levels. v2 rewrote it as its own PagerDuty-style incident system; its decisions are V1 onwards. v1's own log was removed with v1, but the v1 decisions below still hold, and code and docs refer to them by number. Where a V decision says it replaces a v1 number that isn't below (D18, D20–D22, D63), that v1 decision is gone.

- **Owner**: decided by Dylan. Don't change without asking.
- **Proposed**: recommended by an agent and not yet confirmed by Dylan.

## Kept from v1

| # | Decision | Source |
|---|---|---|
| D9, D10 | **Nothing faces the internet.** The hub is reached over the LAN, and over Tailscale when away. | Owner |
| D25 | **Everyone can see every incident**; only the people a rule reaches are notified. | Owner |
| D31 | **After a CODE RED takeover is acknowledged, while the incident is open, a red frame and a slim top bar stay** on screen, so it stays visible but the computer is usable. | Owner |
| D32 | **12-hour AM/PM times** everywhere a person sees a time. | Owner |
| D34 | **The hub has its own SQLite database.** | Owner |
| D35 | **The Stream Deck plugin gets its data from the desktop agent**, never from the hub. | Owner |
| D36 | **Desktop agents must be lightweight** (the budget in `clients.md`). | Owner |
| D37 | **All docs live in `docs/`.** `CLAUDE.md` stays at the root because that's where Claude Code reads it. | Owner |
| D43 | **The desktop agents don't run in CI**; the budget is checked by hand on the Mac and the Windows PC. | Owner |
| D44 | **Everything a person sets up happens in a GUI.** No config files, and nothing needs an API call; the compose file holds only connection details and secrets. | Owner |
| D45 | **Presence comes from any Home Assistant entity** picked per person and signal. | Owner |
| D46 | **Sign-in to the hub uses Dylan's own OIDC provider**; anyone it signs in may use the hub. | Owner |
| D47 | **Desktop agents sign in through OIDC too**, then hold a long-lived token of their own (pairing, `clients.md`). | Owner |
| D48 | **Only computer signals come from the agents** (online, in use); everything else about people comes from Home Assistant. | Owner |
| D49 | **Admins are members of the OIDC group `lockdown-admin`** (`LOCKDOWN_ADMIN_GROUP`). | Owner |
| D51 | **Keep files under 300 lines.** | Owner |
| D54 | **CODE RED looks like the reference Dylan shared**: a dark red screen in a thick red frame, "THREAT LEVEL ALERT / CODE RED", the incident on a red band with hazard tape, and an outlined "I understand." | Owner |
| D56 | **The Stream Deck has one key, Status**, which opens the worst incident's sheet on the computer. | Owner |
| D60 | **The JSON API is an extra for people's own scripts** and never changes setup. | Owner |
| P34 | **Pairing a computer uses the native-app loopback flow** (RFC 8252 with PKCE) and a one-time code that lasts 5 minutes. | Proposed |
| P35 | **The agent connection is a WebSocket on the hub's one port**, and the hub sends the whole list of open incidents whenever it changes, never a diff. | Proposed |
| P39 | **The Stream Deck socket**: the agent listens on `127.0.0.1` and writes `streamdeck.json` (port and key) for the plugin, readable only by the user. | Proposed |

## Why v2

| # | Decision | Source |
|---|---|---|
| V1 | v1 strayed too far from PagerDuty in how alerts are triggered and in how it works with Grafana. v2 is **its own independent system, like PagerDuty**: its own trigger API, a better alert page, and **light mode only**, with a **UI that follows PagerDuty's closely** (top nav, an incidents table with filters and bulk actions, and an incident page with a timeline). | Owner |
| V2 | **Keep the clients**: the desktop agent, the Stream Deck plugin and the protocol crate are adapted to v2's model. **The hub and the docs are rewritten.** No v1 data is migrated. | Owner |

## Model

| # | Decision | Source |
|---|---|---|
| V3 | **Grafana is just an alert source.** It sends to a Lockdown integration the same way it sends to PagerDuty. Lockdown owns services, urgency, routing, escalation, maintenance windows and silences. Nothing is synced into Grafana. Replaces D20–D22 and the Grafana half of D44. | Owner |
| V4 | **Trigger API: Lockdown's own friendly API, plus a PagerDuty Events v2-compatible endpoint.** The native API needs only a title and an integration key. The compatible endpoint lets Grafana's built-in PagerDuty contact point, and any other tool that speaks Events v2, work unchanged. | Owner |
| V5 | **PagerDuty's model without on-call schedules**: services; integrations, each with its own key; an escalation policy per service; alerts grouped into incidents by dedup key; and each person's notification rules. No rotations, overrides or teams. | Owner |
| V6 | ~~Urgency and priority, as in PagerDuty.~~ **Replaced by V43**: one urgency in three levels. (It replaced v1's E / P-high / P-medium / P-low, D63.) | Owner |
| V7 | **The desktop is a contact method.** Each computer is a contact method with a style (banner, popup or full CODE RED takeover). A person's notification rules pick one per urgency, e.g. "Emergency: Mac takeover immediately, iPhone critical push after 2 minutes". | Owner |
| V8 | **No hard-wired safety rules.** Notifications follow the policy and the person's rules exactly, as in PagerDuty. v1's safety rules are dropped. | Owner |

## Home Assistant

| # | Decision | Source |
|---|---|---|
| V9 | **A custom Home Assistant integration** (HACS, Python) replaces the blueprints and MQTT. It does four things: **(a)** Lockdown lists HA's notify services and scripts, and people pick them as **contact methods** in their notification rules (e.g. a critical push to Dylan's iPhone, or `script.flash_office_red`); **(b)** HA services `lockdown.trigger`, `lockdown.acknowledge` and `lockdown.resolve`; **(c)** **Lockdown entities** in HA (open incidents, highest urgency and so on) for dashboards and light automations; **(d)** HA **presence** (home, awake, in a meeting, at a computer) as conditions on notification rules, as in D45. | Owner |
| V10 | **MQTT and Mosquitto are dropped.** The HA integration talks to Lockdown over its API and a WebSocket. | Owner |

## Build

| # | Decision | Source |
|---|---|---|
| V11 | **The web UI stays server-rendered (Rust templates + htmx + SSE)** in one binary with no JS build step, restyled after PagerDuty. | Owner |
| V12 | **The UI mockup comes first** (`mockup/`), to settle the look before the spec and the hub are written. | Owner |
| V13 | The HA integration is Python because Home Assistant requires it, in the same way the Stream Deck plugin is TypeScript. | Proposed |

## Proposed while writing the spec

Dylan said the mockup "looks good" without answering the four follow-up questions, so the mockup's answers are used and recorded here as Proposed.

| # | Proposal | Why |
|---|---|---|
| V14 | **Assignees accumulate.** When escalation reaches a later layer, its people are added and earlier assignees stay assigned. The first ack stops everything, and whoever acked becomes the only assignee. | As mocked (Dylan and Sam both assigned). In a household, the first person told is still the best one to act |
| V15 | **Drills stay.** Start them from the Incidents page; they're labelled DRILL everywhere. | As mocked. Testing the setup end to end matters more once the safety rules are gone (V8) |
| V16 | **Integration keys go in the `Authorization` header or at the end of the URL.** | The friendliest option for tools that can only call a URL |
| V17 | **Keep `/healthz` and a small `/metrics`; drop v1's Grafana dashboard** of Lockdown's own health. | The Incidents page is the dashboard now |
| V18 | **The v2 hub replaced `crates/hub` in place**, with the same crate name, Dockerfile path and CI, on the `lockdown-v2` branch until it was merged into `main`. | CI and deployment keep working without changes |
| V19 | **The HA integration connects to the hub** over a WebSocket, set up in HA's UI with a connection token from the hub page. No HA token goes in compose. | Everything stays in a GUI, and it removes a secret |
| V20 | **Integration keys are stored hashed** (SHA-256) and shown in full only when created or rotated. | The keys are bearer secrets |
| V21 | **Alerts during a maintenance window are recorded as suppressed** and open no incident. | PagerDuty drops them; keeping them answers "did anything happen while I was working on it?" |
| V22 | **Timers are rows in SQLite** (`jobs`), so a restart loses none. | v1 rebuilt its timers from state, which was harder to test |
| V23 | **The first sign-in creates the person.** There's no linking step. | v1's linking page existed only because people were made before they signed in |
| V24 | **The trigger API answers with plain-language errors** and accepts common alternative field names (`summary`, `message`, `dedup_key`, `ack`). | "Way more friendly" (V1) |
| V25 | **Replaced by V49.** ~~Each service has a Trigger an alert page~~ that sends through the same parser and engine as `POST /api/v2/alerts`, optionally as one of the service's integrations, and shows the same call as curl, Python, a Home Assistant action (a `rest_command` until phase 3) and JavaScript. There's no separately labelled test alert. | Dylan asked to trigger from the UI "the same as the API" and to see the options, and said a "test" path isn't needed |
| V26 | **Reassign and Escalate put an acknowledged incident back to triggered.** | The new assignees are being asked to act, so their rules must run |
| V27 | **A rule can target "every desktop" or "every phone"** instead of one contact method; new people's default rules do. | The defaults work as soon as a device is added, with no rules to edit |
| V28 | **Until the HA integration exists, HA contact methods are typed in** (service or script name), and deliveries are recorded as not connected. Since phase 3 they're picked from what HA reports, and typing them in stays as a fallback. | Phase 2 can be built and tested before phase 3 |
| V29 | **Anyone signed in can start, plan and end maintenance;** escalation policies and service settings stay admin-only. | Whoever is working on the freezer is the one who knows to silence it |
| V30 | **A push's Acknowledge action names the incident and the contact method** (`LOCKDOWN_ACK_1041_7`), and the hub records the acknowledgement as that method's person. | HA's notification-action event doesn't say whose phone it was reliably; the contact method does |
| V31 | **Notify services aren't told when an incident is acknowledged or resolved.** Phones are cleared by tag and scripts run again with the new event. | A TV or speaker announcing "resolved" is noise; a script needs it to put the lights back |
| V32 | **The integration's tests live in `tests/lockdown_ha/`**, use `pytest-homeassistant-custom-component` against a fake hub, and are linted with ruff (`ruff.toml`). | A folder named `homeassistant` would shadow HA's package; ruff is HA's own linter |
| V33 | **One HA connection per hub.** A new connection token, once used, replaces the old link, and the hub page's **Disconnect** forgets it, so HA asks for a new token (reauth). | One household, one Home Assistant |
| V34 | **A desktop delivery is sent only when the agent confirms it** with `shown` (10 seconds), and failed otherwise; a computer that isn't connected is recorded as not connected. The other rules carry on either way. | "Sent" should mean it was on the screen, as a push's "sent" means HA took it |
| V35 | **At a computer is yes if any of the person's paired computers is online and in use, no if none is, unknown with no paired computer.** The hub keeps the paired computers in memory so presence never waits on the database. | A computer that's off or asleep isn't being sat at; rules read presence inside the engine's transaction |
| V36 | **A desktop alert closes when the incident is acknowledged by anyone or resolved**, and a takeover then becomes the frame and bar (D31) until it resolves. v1's per-person CODE RED (D18) is gone. | Acknowledging stops escalation for everyone, as in PagerDuty |
| V37 | **Desktops can't be typed in as contact methods; pairing makes them**, and unpairing deletes them. An admin can pair a computer for someone else. The siren plays only with a takeover. | A desktop contact method without an agent could never be reached |

## Phase 5

| # | Proposal | Why |
|---|---|---|
| V38 | **Personal API tokens** (`ldk_…`) are made by their own person on **People › (person) › API tokens**, stored hashed and shown once. Admins can see and revoke anyone's, but can't make one for someone else. | A token acts as its person, so making one for someone else would let an admin act as them |
| V39 | **The scripts API reads incidents and services and does what the incident page's buttons do** (acknowledge, un-acknowledge, resolve, escalate, snooze, notes), as the token's person. It never changes setup (D60), and reassign and merge stay on the pages. An action that changes nothing is 409. | Enough for a script or a shortcut to act on an incident; the rest needs a person looking at the page |
| V40 | **Nightly backups**: the first check after 3 AM local time writes `VACUUM INTO /data/backups/lockdown-YYYY-MM-DD.db`, keeps the newest 14 and removes expired sign-ins. A new hub backs up at once. The Integrations page shows the last run, or its error. Incidents aren't pruned. | As v1 did; a household's history is small, so there's nothing worth deleting |
| V41 | **`/metrics` adds `lockdown_agents_connected` and `lockdown_backup_last_success_timestamp_seconds`** (only once a backup has worked), so VictoriaMetrics can alert on a stale backup. | V17's metrics, plus what an outside monitor needs |
| V42 | **The docs moved from `docs/v2/` to `docs/`, and v1's docs, HA blueprints and Grafana dashboard were removed**, so `lockdown-v2` merges into `main` as a fast-forward with CI unchanged. | One system, one set of docs |

## After first use

Dylan's fixes after trying the merged v2, in December 2026.

| # | Decision | Source |
|---|---|---|
| V43 | **One urgency, in three levels: Emergency (red), Urgent (orange) and Can wait (blue).** It says how bad an incident is, decides how people are told (each person has rules per level) and sorts the list. There's no priority. Resolved is green. Replaces V6. Existing data moved over: high with P1 or P2 became Emergency, other high Urgent, low Can wait; each high-urgency rule became an Emergency rule and an Urgent copy. | Owner |
| V44 | **Severity maps to urgency in one fixed way**: `critical` → Emergency, `error` → Urgent, `warning` and `info` → Can wait. The severities are PagerDuty Events v2's, which Grafana sends; pages that show the mapping say so. An event that names its own urgency keeps it. | Owner |
| V45 | **No drills.** The drill option, its label and its colours are gone everywhere. Incidents opened from the page read as opened by hand. | Owner |
| V46 | **A maintenance window covers chosen services or Everything** (every service, including ones added later), starts now or at a time, and lasts a length rather than running to an end date. It can be edited after it's made (a started one keeps its start), and lists say when it starts or ends and how long it lasts, with exact times on hover. What it held back is listed on the window's page, not the service's. Ticking Everything (or a policy layer's Everyone) clears the single choices, and ticking one clears it. | Owner |
| V47 | **A note's writer can edit it**, and only them. The timeline marks it edited. | Owner |
| V48 | **Skipped and failed notifications stand out in the timeline** with their own colour and label; the Live badge only reports whether updates are arriving, and Snooze is a menu of lengths. | Owner |
| V49 | **One New incident page** replaces New incident and Trigger an alert: a service, what's wrong and how urgent. The API's options (send through an integration, action, dedup, severity, source, details, links, and the same call as code) are under Advanced, and using any of them sends it as an API event. Replaces V25. | Owner |
| V50 | **Notification rules are edited in place on the person's page**: Edit opens the row as a form. Without JavaScript the same form is a page of its own. | Owner |
| V51 | **The avatar opens a menu** (my profile, rules, policies, API tokens, sign out), and **a person's page lists their escalation policies**, where admins can add them to a layer or take them off. | Owner |
| V52 | **Lists are rows that fit phones and desktops**: incidents (with the urgency as the row's edge), services, a service's own incidents (its All incidents tab), integrations and maintenance windows. An integration can be deleted from its service. Adding a second integration of a kind a service already has points to the existing one's setup guide first. The top-level Integrations page is for the hub's own connections (Home Assistant, backups), not every key. | Owner |
| V53 | **Migrations run with foreign keys off and are checked after** (`PRAGMA foreign_key_check`), because sqlx runs each in a transaction where the pragma can't change, and rebuilding a table (V43) needs it off. | Proposed |
| V54 | **Pairing a computer leaves htmx out**: the confirm form posts normally, so the browser itself follows the redirect to the agent's loopback page. (htmx followed it with its own headers, which made it a cross-site request the agent refused.) | Proposed |

## Deleting

Dylan asked to delete services, incidents, maintenance windows and people "like it never existed", and anything he makes; his answers settled the details.

| # | Decision | Source |
|---|---|---|
| V55 | **Anything a person makes can be deleted, as if it never existed**: services, incidents, maintenance windows, people and notes, as well as integrations, escalation policies, contact methods, rules, computers and API tokens. What hangs off it goes too, and so do its audit lines; a delete records nothing. **Only resolved incidents can be deleted**, and a service only once its incidents are resolved; it takes its incidents, alerts (also ones merged elsewhere), integrations and keys, held-back alerts, and the windows that covered only it. **A deleted person's account and setup go** (sign-ins, computers, tokens, contact methods, rules, presence, policy layers, assignments, notifications), but incident timelines keep what they did and wrote, no longer linked to them; if they sign in again they start over (V23). **Admins delete services, incidents and people**, not themselves; anyone deletes a maintenance window (V29) and their own notes. A deleted incident's number isn't reused. | Owner |
| V56 | **Deleting a lot of history asks first.** A service or person has a confirm page that counts what goes and says what stays; a service with incidents needs its name typed. Deleting more than 10 incidents at once needs their count typed. A window or note asks in a dialog. The nightly backups (V40) still hold a copy for up to 14 days. | Owner |
| V57 | **Home Assistant removes a deleted service's entity**, and the hub sends HA a fresh snapshot whenever a service is added, renamed or deleted (a change for incident 0), not only when an incident changes. | Proposed |
| V58 | **Policy layers get presence conditions, and unknown presence can wait.** A layer has the same "Only if" as a rule, checked for each person on it, so only those who match are assigned. Layers and rules each choose what an unknown signal does: go ahead anyway (the default, as before) or **wait** until it's known, then assign or run if it matches and the incident is still triggered. A layer that assigns nobody still waits out its delay before escalating. Acknowledging, resolving or reassigning lets go of everything waiting. | Owner (conditions per layer, wait until known, empty layers wait, rules get the choice too); the per-second re-check of a `held` table is Proposed |

## Resolved notifications and the health check

Dylan asked to be told when alerts resolve, as a separate level beside the three urgencies, and for an hourly check-in with Cronitor that fails when something is disrupted. His answers settled the details.

| # | Decision | Source |
|---|---|---|
| V59 | **Each person has a fourth rule list, Resolved (green)**, beside Emergency, Urgent and Can wait. When an incident resolves, by any means (a source, auto-resolve or a person), its rules run once for everyone who was assigned to it or sent a notification about it, **except whoever resolved it**. They can use any contact method: a desktop shows a green banner that closes by itself after a minute, a push goes in the rule's style with only an Open button, a notify service gets "Resolved · Appliances · #1041", and a script runs with `event: resolved_notice`. "When" and "Repeat" don't apply. Conditions are checked as usual, but an unknown signal can't wait, so a rule set to wait is skipped. A merged incident tells nobody, and nor does one that resolved before anyone was assigned. New people, and everyone when it was added, start with every desktop as a banner and a quiet push when they're not at a computer. V31 still holds for the usual follow-up: this is a rule the person chose. | Owner (levels, every resolve, assignees only, not the resolver, the defaults); the minute on screen, skipping a waiting rule and leaving merges out are Proposed |
| V60 | **An hourly health check reports to a monitor**: when `LOCKDOWN_HEARTBEAT_URL` is set, the hub calls it every hour (first a minute after start) with `state=complete`, or `state=fail` and a `message` naming each problem: Cronitor's telemetry API. It fails when a notification **failed** in the last hour (not skipped or not connected) or an integration has gone quiet (V61). A monitor that stops hearing from the hub alerts by itself, so a hub that's down is caught too. The Integrations page shows the check and the last report. The hub calls the URL itself, since its image has no shell or curl; it's the one outgoing call the hub makes, and nothing faces the internet (D9). | Owner (a URL the hub calls, the two checks, failed only); the first report after a minute and the page card are Proposed |
| V61 | **An integration can expect an event at least every N hours** (1 to 720, off by default), set on its page. Past that, the health check fails and names it. It can also be **heartbeat only**: its events update its last event time and open no incidents (the API answers `heartbeat`). A Grafana integration's page shows how to send a watchdog (an always-firing `vector(1)` rule, repeated hourly, to a second, heartbeat-only Grafana integration expected every 2 hours), so Lockdown notices when Grafana itself is down. | Owner |
