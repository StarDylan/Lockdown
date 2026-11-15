# Decision log

Decisions are listed in the order they were made.

- **Owner**: decided by Dylan. Don't change without asking.
- **Proposed**: recommended by the planning agent and not explicitly confirmed by Dylan. Follow unless there's a concrete reason not to; record any change here.
- **Superseded** means a later decision replaced it. These are kept so the reasoning can be followed.

## Goals and scope

| # | Decision | Source |
|---|---|---|
| D1 | Build a **self-hosted alarm system with severity levels**, going beyond Grafana's email notifications. Example: a warm fridge pushes to every household member, while something burning shows big red text on the computer. The reference images were a red full-screen "THREAT LEVEL ALERT / CODE RED" takeover with an "I understand." button, and a black-and-white hazard-striped "pre-activation" popup. | Owner |
| D2 | **Integrate Home Assistant**, e.g. turn lights red. | Owner |
| D3 | The household has **one macOS and one Windows** computer. | Owner |
| D4 | **MQTT (Mosquitto) already runs** and is used. | Owner |
| D5 | **Home Assistant sends the phone pushes.** ntfy, from the first draft, was dropped. | Owner |
| D6 | **Rust for efficiency**, with the hub in a **Docker container**. | Owner |
| D7 | **No manual config-file editing.** Configuration happens in a GUI, preferably an existing open-source one. | Owner |
| D8 | **Phones are iPhones.** Use HA Companion **critical alerts** for Levels 3–4. | Owner |
| D9 | **Mosquitto is not exposed to the internet**, and stays on the internal Docker network. | Owner |
| D10 | Desktops reach the hub over the **LAN, and over Tailscale when away**. Dylan **already uses Tailscale**. | Owner |
| D11 | **HA, Grafana and Mosquitto all run on one Docker host.** The hub joins that Docker network. | Owner |
| D12 | HA devices available: **colour smart lights** and **smoke/CO/leak sensors**. There are **no sirens and no smart speakers**, so no siren or TTS outputs. | Owner |

## Alarm model

| # | Decision | Source |
|---|---|---|
| D13 | **Five levels**: 1 Info, 2 Notice, 3 Warning, 4 Critical, 5 Emergency (numbered from 1 since D52). | Owner, superseded by D55 |
| D14 | Ack scope: "per-device" at first, then refined by D18. | Owner, superseded by D18 |
| D15 | **Escalation is configurable like PagerDuty**: steps of who to notify, a wait, repeats, then the next step. | Owner, superseded by D55 |
| D16 | **The first ack stops later escalation steps.** People already notified keep getting repeats until they each ack. | Owner, superseded by D55 |
| D17 | An alarm ends when **the source clears it** (Grafana resolved) **or someone presses the manual All clear button**. | Owner |
| D18 | **Each desktop is linked to a person** (an HA person). An ack on any of a person's devices counts for all of them, e.g. acking on the Mac stops that person's iPhone repeats. Takeovers close per person. | Owner |
| D19 | Escalation policies were at first going to be edited in an **HA blueprint**. | Owner, superseded by D21 |
| D20 | **Wire into Grafana's alerting** for self-hosted use. | Owner |
| D21 | **Escalation policies are edited in Grafana's notification policy editor** ("that has a much nicer policy editor"). | Owner, superseded by D55 |
| D22 | **Everything goes through Grafana**, since all data is already piped there. Fire was only an example; there's no direct HA → hub path for alarms. | Owner, relaxed by D61 and D62 |
| D23 | Some alarms are **personal** (e.g. a missed meeting) and some are **household**. This must be **configurable**. | Owner |
| D24 | Audiences to support: **a specific person, everyone, whoever's home, whoever's at a computer, admin only, and person + backup**. | Owner, superseded by D55 |
| D25 | **Everyone can see every alarm** in the alarm list, including personal ones. Only the targets are notified. | Owner |
| D26 | **Smart escalation where wanted.** Example: printer out of paper shows a small alert only to someone at a desk, and if nobody is at a desk, goes to phones instead. The routing building blocks must be well thought out (see `routing.md`). | Owner, superseded by D55 |
| D27 | **Ack and All clear need a confirmation page with room for details**, so alarms can be reviewed later. Also support **Unack / "Mark as triggered"**, following **PagerDuty's UI**. | Owner, superseded by D57 and D58 |

## Surfaces

| # | Decision | Source |
|---|---|---|
| D28 | Status page: at first "HA dashboard only". | Owner, superseded by D33 |
| D29 | Alarm list in the **desktop tray**, an **HA card** (superseded by D33) and a **Grafana dashboard**. | Owner |
| D30 | **Custom Stream Deck plugin**: a status key plus per-alarm keys, rather than the generic HA Stream Deck plugin. | Owner, superseded by D56 |
| D31 | **CODE RED after ack, while unresolved:** keep **red bars and a red frame** on screen so the alarm stays visible but the computer is usable. | Owner |
| D32 | **Use AM/PM (12-hour) times**, not 24-hour. | Owner |
| D33 | **The hub serves its own small web page.** It has the **chain builder** and **replaces the HA alarm card** as the alarm list and history. | Owner |
| D34 | **The hub has its own SQLite database** for tracking. | Owner |
| D35 | **The Stream Deck plugin gets its data from the desktop agent**, with no duplicate network requests. | Owner |
| D36 | **Desktop agents must be lightweight**, with careful attention to resource use. | Owner |

## Build and deployment

Dylan's answers to the open questions, given when Phase 1 started.

| # | Decision | Source |
|---|---|---|
| D37 | **All docs live in `docs/`.** The README moved to `docs/README.md` (GitHub shows it on the repo page). `CLAUDE.md` stays at the root because that's where Claude Code reads it. | Owner |
| D38 | **Docker network and container names, and whether Mosquitto needs a login, are Dylan's to set.** The repo ships only a sample, `compose.sample.yml`. | Owner |
| D39 | **Images are built and pushed by Woodpecker CI** using Dylan's plugins (`StarDylan/Woodpecker-CI-Plugins`: `zot-publish`, `s3-cache`), to the zot registry. | Owner |
| D40 | **HA data reaches Grafana through VictoriaMetrics**, which ingests from HA and which Grafana reads. VictoriaMetrics also scrapes the hub's `/metrics`. | Owner |
| D41 | **Grafana 13.0.2.** It can be updated if needed. | Owner |
| D42 | **Work meetings are in a Google Calendar, ideally handled by HA** (its Google Calendar integration). The hub reads the calendar entity through HA. | Owner |
| D43 | **The desktop agents don't run in CI.** Dylan's CI has no macOS runner, only Windows. The resource budget (D36) still applies and is checked by hand on the Mac and the Windows PC. This replaces the GitHub Actions budget check in the original plan. | Owner |
| D44 | **Everything is done in the hub page; nothing needs an API call.** The Phase 1 JSON API and its admin token are gone. Replaces P19. | Owner |
| D45 | **Presence comes from any Home Assistant entity Dylan picks** (binary sensor, input boolean, person, calendar…), with the states that count as "yes", per person and per signal (home, awake, in a meeting). Replaces P18. | Owner |
| D46 | **Sign-in to the hub page uses Dylan's own OIDC provider.** Anyone the provider signs in may use the hub. Replaces the passwords in P11. | Owner |
| D47 | **Desktop agents sign in through OIDC too, then get a long-lived token of their own.** Replaces the 6-digit pairing code in P11. | Owner |
| D48 | **Only computer signals come from the agents**: the computer is on (agent online), someone is using it, which alarms it's showing. **Everything else comes from Home Assistant.** What the agents report is published to HA over MQTT, so HA, VictoriaMetrics and Grafana see it from HA; the hub's `/metrics` keeps only its heartbeat and alarm counts. **Mic and camera aren't used at all** (a meeting can be joined from a phone). "Free" means only "not in a meeting", from one HA entity. Replaces P26. | Owner |
| D49 | **Admins are members of the OIDC group `lockdown-admin`**, configurable with the `LOCKDOWN_ADMIN_GROUP` env var. | Owner |
| D50 | **Work directly on `main`** for now; nothing is production-critical yet. | Owner |
| D51 | **Keep files under 300 lines.** | Owner |
| D52 | **Levels run 1 to 5**, not 0 to 4: Level 5 Emergency is the top. Grafana rules keep using the `severity` names, so only stored numbers move (migration `0003`); MQTT's `sensor.lockdown_level` is still 0 when nothing is active. | Owner, superseded by D55 |
| D53 | **No "all clear" push.** When an alarm resolves, its alerts are removed from the phones it reached (by tag), and nothing new is sent. | Owner |
| D54 | **CODE RED looks like the reference Dylan shared**, not copied: a dark red-tinted screen inside a thick red frame, "THREAT LEVEL ALERT / CODE RED" in red at the top, the alarm on a red band across the middle, an outlined "I understand." below, with some red-and-black hazard tape (`desktop-agent.md`). | Owner |

## Proposed by the planning agent

| # | Proposal | Why |
|---|---|---|
| P1 | The hub is **Rust: axum + tokio, sqlx (SQLite), rumqttc**. The web page is **server-rendered (askama) + htmx, with live updates over SSE**, all built into the single binary with no JavaScript build step. | D6 and D36 apply to the hub too. One binary is easier to deploy. |
| P2 | **Desktop agent: native Rust, no web view** (tray-icon/muda for the tray; Slint windows created only when needed and then destroyed). **Tauri was dropped**: its WebView2 processes cost about 100 MB on Windows. | D36 |
| P3 | *(Superseded by D55.)* Alarm labels: `severity` (`info`/`notice`/`warning`/`critical`/`emergency` → 0–4), `route`, and optionally `person`, `backup`, `kind` (`condition` by default, or `event`) and `depends`. The first draft used a `for` label, which `route` replaced. | D23, D26 |
| P4 | *(Superseded by D55.)* **A route is a Grafana notification policy**, matched on the `route` label. Its steps are sibling child policies, and each step's contact point is a hub **target chain**. Alarms without a route label use `household`. | D21, D26 |
| P5 | *(Superseded by D55.)* **Chains are defined in the hub's chain builder and stored in SQLite.** The hub syncs each chain to a Grafana webhook contact point (`…/hooks/grafana/<chain-slug>`), provisioned as "managed by Lockdown" so it's edited only in the hub. The earlier idea of writing chains as URL syntax was dropped once D33 added the builder. | D7, D33 |
| P6 | *(Superseded by D55.)* **The hub runs the escalation timers.** Grafana's policy tree is the source of truth for step definitions (delay, repeat, contact point). The hub reads it through Grafana's API and runs the timers itself, because "mark as triggered", snooze, "escalate now" and ack timeouts all need hub-side timers. Grafana's own webhook calls are used for fired/resolved and as a backstop. **Validate in Phase 1.** | D21, D27 |
| P7 | **The hub talks to Home Assistant through HA's WebSocket API** (long-lived token) for presence (person states, the iOS Focus sensor), calendar state, sending pushes (`notify.mobile_app_*`) and receiving notification-action events. **MQTT** is used for HA discovery entities, the retained `lockdown/state` the light automations read, and the hub's last-will (online/offline). | Removes the need for a separate HA dispatcher automation and config files |
| P8 | *(Superseded by D55.)* **Ready-made chains and routes** are created on first start (listed in `routing.md`). | Works out of the box |
| P9 | *(Superseded by D55.)* **Safety rules** that no route can break (listed in `routing.md`). | Safety |
| P10 | **An acked but unresolved P1 (once Level 4) alarm keeps an amber frame and bar**, mirroring D31. It can be turned off per level in the agent's settings. | Consistent with D31 |
| P11 | *(Superseded by D46 and D47.)* **Hub page sign-in**: each person has a password and "remember this device"; roles are admin and member. **Desktop agents pair with a 6-digit code** from the Devices page. | D18 needs to know who acked |
| P12 | **The All clear reason is required** (Fixed / False alarm / Planned work / Duplicate / Other); since D58 it's a picker beside the button, defaulting to Fixed. *(The per-action notes were replaced by D57.)* **The fastest emergency paths need no typing**: the CODE RED "I understand." button and the iPhone Acknowledge button. | D27, balanced against speed in an emergency |
| P13 | **Self-monitoring**: the hub's MQTT last-will lets an HA automation push "hub offline" directly. A Grafana "hub heartbeat missing" rule goes to the **existing email contact point**. On startup the hub reconciles with Grafana's list of active alerts. | A silent alarm system is worse than none |
| P14 | A **Grafana dashboard** remains optional, built on the hub's `/metrics`. The hub page's History is now the main way to look back. | D29, D33 |

## Proposed while building Phase 1

| # | Proposal | Why |
|---|---|---|
| P15 | *(Superseded by D55.)* The hub's routes live under **one top-level "Lockdown" policy matching `severity=~"info\|notice\|warning\|critical\|emergency"`**, inserted first in the policy tree. `household` matches `route=~"\|household"`, so alarms without a route label go there. The hub inserts it once (first start); after that it only reads it, and deleting it is respected. | Existing rules without a Lockdown severity keep going to Dylan's email. Stories 8 and 10 need only `severity` |
| P16 | **An alarm is identified by a hash of its labels** (excluding Grafana's internal `__…__` labels), not by Grafana's fingerprint. Grafana's fingerprint is stored too. | The webhook and the active-alerts API may not agree on fingerprints; labels are the same in both |
| P17 | **People are imported from HA `person.*` entities** the first time the hub sees them: notify service `mobile_app_<device>` and awake sensor `binary_sensor.<device>_focus` from the first device tracker; HA administrators get the admin role. All of it can be changed later (Phase 2 page; Phase 1 API). | No typing to get started (D7) |
| P18 | *(Superseded by D45.)* **"Awake" means the iOS Focus sensor is off.** HA's Focus sensor doesn't say which Focus is on, so any Focus (Work too) counts as not awake. Each person's awake entity can point at something better, e.g. an input boolean or sleep sensor. | It's what HA offers |
| P19 | *(Superseded by D44.)* Until Phase 2 adds sign-in, the hub has a **JSON API protected by an admin token** (`lockdown-hub token` prints it) and a **read-only page** (alarm list and timeline). | Stories 7 and 9 need All clear before the page exists |
| P20 | *(Superseded by D55.)* A step's **raise** and a route's **ack timeout** are hub settings (`route_settings` table), since Grafana's policies can't hold them. The ready-made `critical` route's step 3 raises to Level 5. | `routing.md` § Building blocks |
| P21 | *(Superseded by D55.)* **Level 5 repeats at least every minute**, whatever the route's repeat interval. | `routing.md` § Levels |
| P22 | *(Superseded by D55.)* **Quiet hours are Grafana mute timings**, and the hub applies them below Level 5. Reconciliation skips muted alerts. The hub reads the mute timings (`/api/v1/provisioning/mute-timings`) every minute along with the policy tree. A hub-run step, repeat, Follow delivery or re-alert (snooze end, ack timeout, Mark as triggered) that falls inside one of its step's mute timings, or outside all of its active timings, is **held and sent when they end**, with a "Quiet hours" entry on the timeline. A step's mute and active timings are inherited from its route policy (then the Lockdown policy) unless the step sets its own list. A timing name Grafana doesn't know is ignored, and a time range that ends before it starts (`22:00`–`07:00`) runs overnight. | Grafana owns quiet hours (D44); the hub runs the timers (P6), so it has to check them itself |
| P23 | An **All clear silence lasts until the source recovers, at most 30 days**. While a resolved alarm's source still fires (All clear, or an acked `kind=event`), Grafana firing the same series doesn't start a new alarm. | `alarm-lifecycle.md` |
| P24 | `switch.lockdown_drill_mode`: **on starts a P1 (once Level 4) drill, off clears every drill.** `lockdown/state` carries `drill: true` while a drill is active, so light automations can tell. | The switch was listed without a meaning |
| P25 | **Container image: a static musl binary on distroless** (about 15 MB, runs as non-root), with a `healthcheck` subcommand for Docker's HEALTHCHECK. | D6, D36 |
| P26 | *(Superseded by D48.)* The missed-meeting rule uses **only the hub's metrics** (`lockdown_presence_in_meeting`, `lockdown_presence_mic_active`), so it doesn't depend on how HA's calendar is named in VictoriaMetrics. | D40, D42 |

## Proposed while building the hub page

| # | Proposal | Why |
|---|---|---|
| P27 | The page is **askama templates plus a little plain JavaScript** (live reload over SSE, Enter/Esc on sheets, the entity pickers' "right now"), instead of htmx. Every page also works without JavaScript; the chain builder's buttons are plain form posts. | Nothing to vendor or build; P1's goal (no JS build step, one binary) is kept |
| P28 | **First sign-in links the account to a person**: automatically when the provider's username, name or email matches exactly one person nobody signs in as, otherwise the person picks themselves or is added as new. Admins can unlink a sign-in. | D46 lets anyone in, but acks need a person (D18) |
| P29 | **Sessions last a year** (a cookie holding a random token; only its hash is stored). Roles are re-read from the provider's groups at every sign-in. | Phones on the home screen shouldn't keep asking |
| P30 | The hub **checks the ID token's issuer, audience, expiry and nonce but not its signature**, because it comes straight from the token endpoint over TLS (OIDC Core 3.1.3.7). This needs the provider on HTTPS. | Avoids a JWT/JWKS dependency |
| P31 | People can edit **their own** presence entities and phone; admins edit everyone. | Small household; still keeps chains and routes to admins |
| P32 | **The page is designed in grayscale; color marks only what needs someone.** A triggered alarm's level numeral and the **hazard strip** (striped in the level's color) across the top of an active alarm's header and the alarms list; a **thin green line** once it's resolved or all is clear. One solid primary button per screen, outlines for the rest. Drills get a solid yellow stamp, nothing like the strip. Titles are the system sans, heavy and tight (Dylan didn't like a condensed display face); section labels are small spaced capitals; times and data are monospace. | Dylan asked for a calmer page: the old one had a badge, a colored border, a pill and a blue button on every row |
| P33 | **CODE RED on the hub page** mirrors the desktop agent (D31). While any E (once Level 5) alarm is active (not held by `depends`), every page has a **red top bar, a red frame** around the window and "CODE RED" in the tab title. Until the signed-in person acknowledges it, a **flashing CODE RED takeover** sits under the bar on every page: an emergency strobe (two quick flashes, then a pause) and moving hazard tape, with a white Acknowledge button (still when the browser asks for reduced motion). A drill shows one black-and-yellow "This is a drill" band in it; after their ack it shrinks to one slim line per alarm until resolved. The red is fixed, not themed. Drills show the DRILL stamp in it. | Dylan: "everyone should know there's a red alert; very in your face" |

## Proposed while building the hub side of Phase 3

| # | Proposal | Why |
|---|---|---|
| P34 | **Linking a computer uses the native-app loopback flow** (RFC 8252 with PKCE): the agent opens `/devices/link` in the system browser, the person signs in to the hub page through OIDC and confirms, and the browser returns to `http://127.0.0.1:<port>/lockdown-callback` with a one-time code (5 minutes) that the agent swaps for its token at `/devices/token`. The hub builds the return address itself, so a code can only go to the computer's own loopback. The agent keeps talking only to the hub, never to the OIDC provider. | D47 without the agent needing its own OIDC client or the token ever showing in a URL |
| P35 | **The agent connection stays a WebSocket** on the hub's one port (Dylan asked whether plain HTTP would be easier; it's already an HTTP upgrade, and MQTT would mean exposing Mosquitto, D9). The hub sends the **whole alarm list whenever it changes** rather than per-alarm updates: it's a few hundred bytes and the agent can't drift out of step. | One connection, nothing to poll (`desktop-agent.md` budget) |
| P36 | *(Superseded by D55.)* A **computer's id is a slug of its name** (`dylans_mac`), so its HA entities read naturally. It counts as **online but not in use** from the moment it connects until it reports otherwise, and coming, going and in-use changes **settle for 2 minutes** before Follow reroutes. | Safety rule 3 (offline means not in use) and rule 4 (settle) |

## Proposed while building the desktop agent

| # | Proposal | Why |
|---|---|---|
| P37 | **Idle time and the lock state are read together every 30 s** (CoreGraphics on macOS; `GetLastInputInfo` and whether the input desktop can be opened on Windows) instead of subscribing to lock notifications, and **sleep is noticed by a jump in wall-clock time** on that tick. The hub settles in-use changes for 2 minutes anyway (rule 4). | One timer, no window or run-loop observers, no extra wake-ups |
| P38 | `AgentAlarm` gains **`my_ack_at`** (for "acked by you 5:31 PM") and **`held`** (`depends`). **CODE RED opens from the alarm list** for any E (once Level 5) alarm this person hasn't acked and that isn't held; popups and toasts still wait for the hub's `alert`. | Without it, an agent restarted or reconnected during an emergency stayed quiet until the next repeat (safety rule 1) |
| P39 | *(Superseded by D56.)* **Stream Deck socket**: `streamdeck.json` holds the port and key; the agent pushes `status`, the plugin sends `press` (open, then confirm) and `open_list` (opens the most severe alarm's sheet, since the tray menu can't be opened from code). | D30, D35 |
| P40 | **TLS is a default cargo feature of the agent.** The hub is plain http on the LAN and the tailnet (WireGuard encrypts it), so it can be built without rustls. | Smaller binary, and the agent can be cross-checked without a C toolchain |
| P41 | **The agent is a workspace member but not a default member**; the hub image's Dockerfile copies its manifest only. CI and `cargo test` never build it (D43). | Shares the lock file and protocol crate without pulling Slint into CI |

## Proposed while building Phases 4 and 5

| # | Proposal | Why |
|---|---|---|
| P42 | **Nightly upkeep after 3 AM local time** (the first 15-minute check after 3 AM, or at once on a fresh hub): `VACUUM INTO /data/backups/lockdown-YYYY-MM-DD.db`, keeping the newest **14**, then pruning **resolved alarms (with their timeline, acks and deliveries) and audit entries older than 2 years, presence history older than 90 days, and expired sessions**. A resolved alarm whose source still fires is kept (P23 needs it). Settings shows the last run, or its error. | `hub.md` promised both; two years keeps History's "fires most often" meaningful, and a day's copy is a few MB |
| P43 | *(Superseded by D56.)* **Per-alarm Stream Deck keys fill by position**: every "Alarm" key on the deck takes the next alarm in reading order (device, row, column), most severe first, so there's nothing to set per key and no property inspector. A second press on an alarm whose sheet is open acknowledges it, or closes the sheet if this person already has. | D44: nothing to configure; P39 already made a second press confirm |
| P44 | *(Superseded by D56.)* **"All clear" and "Test alarm" keys open the hub page** through the agent (`open_all_clear` for the most severe alarm, `open_test_alarm` for Settings › Test alarm), since All clear needs a reason (P12) and a drill needs a level and route. The plugin still talks only to the agent. | D30's optional keys without a second path to the hub |
| P45 | **The status key** is grey when the agent isn't running or the hub can't be reached, a green check when nothing is active (held alarms don't count), **flashing red** while an E or P1 alarm (once Level 4 or 5) is triggered and not acked by this person, and amber otherwise, with the count. Keys are drawn as SVG and sent only when their image changes; the flash timer runs only while flashing. | `streamdeck.md` |
| P46 | **The plugin uses Elgato's SDK 3** (Stream Deck 7.1+, its own Node 24), bundled by esbuild into one `bin/plugin.js`, and is tested in CI against a fake Stream Deck app and a fake agent socket. A shared JSON fixture (`streamdeck/fixtures/status.json`) is checked by both the Rust protocol tests and the plugin's, so the two sides can't drift. | The plugin isn't a desktop agent (D43 doesn't cover it), and it runs anywhere Node does |
| P47 | **The Home Assistant pieces are blueprints** (`homeassistant/blueprints/automation/lockdown/`): lights by level (which lights, the lowest level that changes them, a colour and flash per level, brightness, whether drills light up) and hub offline (which phones, how long, "back online" message). The lights are restored from a saved scene, which is deleted afterwards, so its existence says whether the lights are showing an alarm. | D44: light behaviour is set up in HA's GUI, not by editing YAML |
| P48 | **A Grafana dashboard for import** (`grafana/lockdown-hub-dashboard.json`, Dashboards › New › Import) shows the hub heartbeat and active alarms by level and state. The heartbeat rule stays a rule Dylan makes in Grafana (`install.md`), sent to email. | P14; Grafana owns rules (D44) |

## Changed after Dylan tried it (November 2026)

Dylan's review of the first build: the guide, the People page, CODE RED (desktop and browser), the agent's settings and the Stream Deck status key were good; chains versus routes was confusing.

| # | Decision | Source |
|---|---|---|
| D55 | **PagerDuty-style escalation, replacing chains and routes.** An **escalation policy** (edited by admins on the hub page's Escalation page, picked with the `policy` label, default Household) is a list of **layers**: who to notify (named people, admins, everyone, `$person`, `$backup`), and how long to wait for an acknowledgement before the next layer is reached too. Everyone reached follows their own **notification rules** for the alarm's level (My rules): "after N minutes, push my phone / show on my computers". Rules run **once each and never repeat on their own**, at every level including E. The **first acknowledgement stops everyone's remaining rules and later layers**. A layer that reaches nobody goes to everyone. Presence no longer routes alarms (the People page and HA keep it). **Four levels**: E Emergency, P1 Critical, P2 High priority, P3 Low priority (`severity=e\|p1\|p2\|p3`, stored 4 to 1), each with its own colour and shape (stop sign, triangle, diamond, circle). The old names still parse (`warning` is P2, `notice` and `info` are P3) and the old `route` label still picks the policy of the same name. Grafana keeps rules, levels, silences and quiet hours (mute timings on the one Lockdown policy); Grafana's policy tree no longer has steps. | Owner |
| D56 | **The Stream Deck has one key, Status.** The Alarm, All clear and Test alarm keys are gone ("we'll never see enough detail"). Pressing Status opens the most severe alarm's sheet on the computer. | Owner |
| D57 | **One note per alarm**, a text field anyone can double-click to edit at any time (history keeps each edit). Ack, All clear and the other actions no longer take a note, and the iPhone's "Ack with note" button is gone. | Owner |
| D58 | **Ack, then All clear, is the main path**: one big green button, one click, with Undo straight after. All clear's reason is a picker beside it. Mark as triggered, Snooze, Escalate now and Reopen live under **More** and keep a short sheet that says what they'll do. | Owner |
| D59 | **Desktop cards (P3, P2) stay until acknowledged**, with an Ack button and Open; no close button, no timeout. | Owner |
| D60 | **A JSON API for people's own scripts** at `/api/v1`, with a step-by-step guide on the Guide page's new **API** tab. Each person makes their own tokens there (shown once, revocable); a token acts as its person. D44 still holds: nothing needs the API. | Owner ("a nice API that people can use", November 2026) |
| D61 | **The API can raise real alarms** (`POST /api/v1/alarms`), not only drills. They go through escalation policies and everyone's rules exactly like a Grafana alert, and are marked `source: api`. This relaxes Grafana-first and D22: Grafana stays the home for alarms on data it already has, and the API is for things it can't see. | Owner ("allow the API to also START real alarms", November 2026) |

## Proposed while making D55 to D59

| # | Proposal | Why |
|---|---|---|
| P49 | **Ready-made policies**: Household (everyone), Person on the alarm, Person then their backup (30 min), Admins, Admins then everyone (10 min). **Default rules** for each person, written the first time they're needed: E: phone and computers right away, phone at 1 and 3 min; P1: phone and computers, phone at 5 and 15 min; P2: phone and computers, phone at 30 min; P3: phone and computers. Migration `0004` drops chains and route settings, maps the stored levels (5→E … 2 and 1→P3), keeps the old route names that match a policy, and fills in who each alarm already reached. | Works out of the box, close to the old ready-made routes |
| P50 | **One Grafana contact point, "Lockdown"** (`/hooks/grafana`), and one plain Lockdown policy, written once (`grafana_policy_v2`), which replaces the old route subtree but keeps any mute or active timings on it; the old chains' contact points are deleted then. `/hooks/grafana/<chain>` still works. | D55 needs no steps in Grafana |
| P51 | **Windows: CODE RED takes the keyboard on the main monitor** (joining the foreground app's input queue to be allowed to) and takes it back every 3 s if another app gets it. Windows keeps its taskbar above every always-on-top window except a full-screen one in front, which is why it used to need a click. Keys do nothing on CODE RED, so a stray Enter can't acknowledge it. | D31 must cover the whole screen |
| P52 | **Windows: the frame and CODE RED are pinned to their place as soon as their OS window exists**, and put back 150 ms and 600 ms after the frame is built. Before, only a docked bar was put back, by the 3-second raise, so the frame showed a little low and jumped up a second or two later (commits `861c4a4`, `83c920a`). | The frame "popping" into place |
| P53 | **At most four desktop cards** are stacked; the last one says how many more are in the tray. | Cards no longer go away by themselves (D59) |
| P54 | **What the API covers**: reading status, alarms (with timeline), policies and people; the alarm actions the page's buttons have (ack, all-clear with a reason, unack, snooze for 1 to 1440 minutes, escalate, reopen) and the note, under the same rules; and drills. It **can't change setup** (people, policies, rules stay on the page, D44). Tokens are `ldk_…`, stored as a hash (migration `0005`) like sessions, with their last use; admins see and can revoke everyone's. Bearer only, never the session cookie, so a web page can't call it on someone's behalf. Times are RFC 3339 in the hub's time zone, plus `fired_at_text` ("2:14 AM") for showing to people. Errors are `{"error": "…"}` with 400, 401, 404 or 409. | D60 without loosening D44. Raising real alarms was added by D61 (P55) |
| P55 | **How API alarms behave** (D61). The script sends `title`, `level` and optionally `key`, `policy`, `person`, `backup`, `kind`, `description`, `depends`. Its labels are `alertname` = title, `severity`, `policy`…, plus `lockdown_source=api` and `lockdown_key` (a random one if no key is given); the **dedup key is title + key only**, so repeating with another level is the same alarm (200, nobody notified again). The script ends it with `"resolved": true` (by title and key) or `/alarms/<id>/resolve`, which is "the source recovered" (`resolved_by` `api`). All clear works as for Grafana's alarms, except **no Grafana silence** is made; the alarm stays resolved while the script keeps sending it, until it has said `resolved` once. **Reconciliation leaves API alarms alone**, and the API can't resolve a Grafana alarm that way (409). Grafana's mute timings and silences don't apply to them, because they never pass through Grafana. Any token may raise any level, including E. | Behaves like a Grafana alert, so the rest of the system needs no special cases |

## Changed after the usability review (November 2026)

Dylan asked for a review of Lockdown as a household would use it, from "the plants need watering" to "the house is burning", then picked what to build from it.

| # | Decision | Source |
|---|---|---|
| D62 | **Home Assistant can raise alarms over MQTT**, with no Grafana rule and no config file: an automation publishes the API's JSON to `lockdown/alarms/raise`, and to `lockdown/alarms/resolve` when it's over. Two blueprints make those automations from a form: **alarm from a state** and **alarm from a number**. The hub page's Guide has a **Home Assistant** tab for it. This relaxes Grafana-first and D22 a second time, after D61: Grafana stays the home for metrics and for rules that need history or quiet hours. Mosquitto still isn't exposed (D9); Home Assistant is already on it. | Owner ("please do 1, 2, 3" of the review's list) |
| D63 | **The levels are E Emergency, P-high, P-medium and P-low**, replacing P1, P2 and P3 (`severity=e\|p-high\|p-medium\|p-low`; names "High priority", "Medium priority", "Low priority"). Emergency keeps its name. The stored numbers (4 to 1), colours and shapes don't change. | Owner ("P-high, P-low, etc. keep Emergency") |

## Proposed while making D62 and D63

| # | Proposal | Why |
|---|---|---|
| P56 | **Safety rule 5: if nobody could be told, everyone is tried.** A push counts as sent only when Home Assistant accepts it (the hub waits up to 8 s for its answer), so a missing notify service is a failure with Home Assistant's own words. When every notification an alarm has sent failed and no rule is still to come, the hub tries every person's phone and computers whatever the policy and rules say, then again every minute for 30 minutes, until one gets through or someone acknowledges. Only the first round of failures is written down. The alarm's page shows who **couldn't be told** and why, its row on the list is flagged, and every page says when Home Assistant isn't connected. This overrides someone's choice of, say, computers only for P-low, but only when otherwise nobody at all would hear. | The review found an alarm whose four notifications all failed looked the same as a delivered one |
| P57 | **How MQTT alarms behave** (D62). They are API alarms (P55) with `lockdown_source=mqtt`: same dedup by title and key, same All clear behaviour, ended by the automation. Unlike the API, **MQTT never refuses an alarm that has a title**, because nobody reads an answer: an unknown level becomes P-medium, an unknown policy Household, an unknown person reaches everyone (safety rule 1), and a `notice` on the timeline says so. A Grafana rule with an unknown `policy` gets the same notice. What can't be read at all is logged and published on `lockdown/alarms/error`. Retained messages are ignored (they'd raise again at every reconnect), and the hub's MQTT session is persistent, so the broker holds alarms published while the hub restarts. The blueprints keep a `resolved` true/false in the payload so Home Assistant publishes it as JSON text; they leave an alarm alone while its sensor is `unavailable`. | A real problem shouldn't be dropped for a typo |
| P58 | **Level names in practice** (D63). The label values are `p-high`, `p-medium`, `p-low`, with `high`, `medium`, `low` as short forms. Every older name still parses (`p1` and `critical` are P-high, `p2` and `warning` P-medium, `p3`, `notice` and `info` P-low). One meaning moved: `high` used to be an alias of P2 and is now P-high. **The wire format to the agents and the Stream Deck keeps `p1`/`p2`/`p3`**, so an agent built before D63 works with a newer hub; people never see those. The Lockdown policy in Grafana has its `severity` matcher brought up to date once (`grafana_policy_levels_v3`), leaving the rest of it alone, and a deleted policy stays deleted. | Rules and installed agents keep working through the rename |
| P59 | **Page fixes from the review**: the rule's description shows under the alarm's title; an alarm raised by a script, an automation or a drill says so on the timeline as its own entry instead of "edited the note"; Ack is on every row of the list on phones too. | The review |
