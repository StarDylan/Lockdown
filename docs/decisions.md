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
| D13 | **Five levels**: 0 Info, 1 Notice, 2 Warning, 3 Critical, 4 Emergency. | Owner |
| D14 | Ack scope: "per-device" at first, then refined by D18. | Owner, superseded by D18 |
| D15 | **Escalation is configurable like PagerDuty**: steps of who to notify, a wait, repeats, then the next step. | Owner |
| D16 | **The first ack stops later escalation steps.** People already notified keep getting repeats until they each ack. | Owner |
| D17 | An alarm ends when **the source clears it** (Grafana resolved) **or someone presses the manual All clear button**. | Owner |
| D18 | **Each desktop is linked to a person** (an HA person). An ack on any of a person's devices counts for all of them, e.g. acking on the Mac stops that person's iPhone repeats. Takeovers close per person. | Owner |
| D19 | Escalation policies were at first going to be edited in an **HA blueprint**. | Owner, superseded by D21 |
| D20 | **Wire into Grafana's alerting** for self-hosted use. | Owner |
| D21 | **Escalation policies are edited in Grafana's notification policy editor** ("that has a much nicer policy editor"). | Owner |
| D22 | **Everything goes through Grafana**, since all data is already piped there. Fire was only an example; there's no direct HA → hub path for alarms. | Owner |
| D23 | Some alarms are **personal** (e.g. a missed meeting) and some are **household**. This must be **configurable**. | Owner |
| D24 | Audiences to support: **a specific person, everyone, whoever's home, whoever's at a computer, admin only, and person + backup**. | Owner |
| D25 | **Everyone can see every alarm** in the alarm list, including personal ones. Only the targets are notified. | Owner |
| D26 | **Smart escalation where wanted.** Example: printer out of paper shows a small alert only to someone at a desk, and if nobody is at a desk, goes to phones instead. The routing building blocks must be well thought out (see `routing.md`). | Owner |
| D27 | **Ack and All clear need a confirmation page with room for details**, so alarms can be reviewed later. Also support **Unack / "Mark as triggered"**, following **PagerDuty's UI**. | Owner |

## Surfaces

| # | Decision | Source |
|---|---|---|
| D28 | Status page: at first "HA dashboard only". | Owner, superseded by D33 |
| D29 | Alarm list in the **desktop tray**, an **HA card** (superseded by D33) and a **Grafana dashboard**. | Owner |
| D30 | **Custom Stream Deck plugin**: a status key plus per-alarm keys, rather than the generic HA Stream Deck plugin. | Owner |
| D31 | **CODE RED after ack, while unresolved:** keep **red bars and a red frame** on screen so the alarm stays visible but the computer is usable. | Owner |
| D32 | **Use AM/PM (12-hour) times**, not 24-hour. | Owner |
| D33 | **The hub serves its own small web page.** It has the **chain builder** and **replaces the HA alarm card** as the alarm list and history. | Owner |
| D34 | **The hub has its own SQLite database** for tracking. | Owner |
| D35 | **The Stream Deck plugin gets its data from the desktop agent**, with no duplicate network requests. | Owner |
| D36 | **Desktop agents must be lightweight**, with careful attention to resource use. | Owner |

## Proposed by the planning agent

| # | Proposal | Why |
|---|---|---|
| P1 | The hub is **Rust: axum + tokio, sqlx (SQLite), rumqttc**. The web page is **server-rendered (askama) + htmx, with live updates over SSE**, all built into the single binary with no JavaScript build step. | D6 and D36 apply to the hub too. One binary is easier to deploy. |
| P2 | **Desktop agent: native Rust, no web view** (tray-icon/muda for the tray; Slint windows created only when needed and then destroyed). **Tauri was dropped**: its WebView2 processes cost about 100 MB on Windows. | D36 |
| P3 | Alarm labels: `severity` (`info`/`notice`/`warning`/`critical`/`emergency` → 0–4), `route`, and optionally `person`, `backup`, `kind` (`condition` by default, or `event`) and `depends`. The first draft used a `for` label, which `route` replaced. | D23, D26 |
| P4 | **A route is a Grafana notification policy**, matched on the `route` label. Its steps are sibling child policies, and each step's contact point is a hub **target chain**. Alarms without a route label use `household`. | D21, D26 |
| P5 | **Chains are defined in the hub's chain builder and stored in SQLite.** The hub syncs each chain to a Grafana webhook contact point (`…/hooks/grafana/<chain-slug>`), provisioned as "managed by Lockdown" so it's edited only in the hub. The earlier idea of writing chains as URL syntax was dropped once D33 added the builder. | D7, D33 |
| P6 | **The hub runs the escalation timers.** Grafana's policy tree is the source of truth for step definitions (delay, repeat, contact point). The hub reads it through Grafana's API and runs the timers itself, because "mark as triggered", snooze, "escalate now" and ack timeouts all need hub-side timers. Grafana's own webhook calls are used for fired/resolved and as a backstop. **Validate in Phase 1.** | D21, D27 |
| P7 | **The hub talks to Home Assistant through HA's WebSocket API** (long-lived token) for presence (person states, the iOS Focus sensor), calendar state, sending pushes (`notify.mobile_app_*`) and receiving notification-action events. **MQTT** is used for HA discovery entities, the retained `lockdown/state` the light automations read, and the hub's last-will (online/offline). | Removes the need for a separate HA dispatcher automation and config files |
| P8 | **Ready-made chains and routes** are created on first start (listed in `routing.md`). | Works out of the box |
| P9 | **Safety rules** that no route can break (listed in `routing.md`). | Safety |
| P10 | **An acked but unresolved Level 3 alarm keeps an amber frame and bar**, mirroring D31. It can be turned off per level in the agent's settings. | Consistent with D31 |
| P11 | **Hub page sign-in**: each person has a password and "remember this device"; roles are admin and member. **Desktop agents pair with a 6-digit code** from the Devices page. | D18 needs to know who acked |
| P12 | **The All clear reason is required** (Fixed / False alarm / Planned work / Duplicate / Other). Every other action's note is optional. **The fastest emergency paths need no typing**: the CODE RED "I understand." button and the iPhone Acknowledge button. | D27, balanced against speed in an emergency |
| P13 | **Self-monitoring**: the hub's MQTT last-will lets an HA automation push "hub offline" directly. A Grafana "hub heartbeat missing" rule goes to the **existing email contact point**. On startup the hub reconciles with Grafana's list of active alerts. | A silent alarm system is worse than none |
| P14 | A **Grafana dashboard** remains optional, built on the hub's `/metrics`. The hub page's History is now the main way to look back. | D29, D33 |
