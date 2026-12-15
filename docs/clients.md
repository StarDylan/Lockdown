# Desktop agent and Stream Deck

Each computer runs the **desktop agent** (`crates/agent`), a small native app for macOS and Windows. It's a contact method (V7): people's notification rules send it a banner, a popup or a full CODE RED takeover. Its tray lists every open incident. It tells the hub whether someone is at the computer. A **Stream Deck plugin** (`streamdeck/`) shows one status key and talks only to the agent on the same computer (D35).

## Resource budget (D36)

| | Target |
|---|---|
| Idle memory | **under 15 MB** |
| Idle CPU | **about 0%**, event-driven, about 2 wake-ups a minute |
| Network | **1 connection** to the hub, a ping every 30 s, otherwise only real changes |
| Download | **under 10 MB**, one file |

The agents don't run in CI (D43). The budget is checked by hand: leave the agent idle for 10 minutes on the Mac and the Windows PC and read memory, CPU and wake-ups from Activity Monitor and Task Manager.

How it stays light:
- **No web view, Electron, Node or Python.** The tray and menu are native (`tray-icon`, `muda`). Every window (banner, popup, takeover, frame, bar, sheets, settings) is drawn with **Slint**, made only when needed and destroyed afterwards.
- **The hub pushes; the agent never polls.** If the hub is down it retries with growing gaps of up to 60 s.
- **One check every 30 s** reads idle time and the lock state together. The same tick notices sleep (far more wall-clock time has passed than the tick) and reconnects at once.
- **Presence is sent only when it changes.** The audio device is opened only while the siren plays (two short WAVs built into the binary).
- **The frame is four thin windows per monitor**, not one transparent full-screen window.

## What it shows

- **The tray** lists every open incident, worst first (everyone sees everything, D25), with its urgency, title, number and time, and "acknowledged" or "acknowledged by you". At the top is the status ("Online as Dylan's Mac (Dylan)", "Offline, retrying", "Sign in again"); at the bottom **Settings…** and **Quit Lockdown**. The icon is the worst colour with the count in it. Picking an incident opens its sheet: **Acknowledge**, **Resolve**, **Open in browser** (its hub page).
- **An alert opens only when a rule sends one** to this computer, in the rule's style. A later rule with a stronger style upgrades it. An alert stays until the incident is acknowledged (by anyone) or resolved.
  - **Banner**: a card in a corner (top right on macOS, bottom right on Windows) with **Ack** and **Open**. At most four are stacked; the last says how many more are in the tray. Silent.
  - **Popup**: on top of everything, with **Ack**, **Resolve**, **Open in browser** and **Hide** (the next alert for it brings it back). Silent.
  - **Takeover (CODE RED, D54)**: every monitor goes dark red inside a thick red frame, "LOCKDOWN · THREAT LEVEL ALERT / CODE RED" at the top, the incident on a red band edged with moving hazard tape, and an outlined **"I understand."**, which acknowledges. The siren plays only with a takeover (V37). Once acknowledged, while the incident stays open, a **red frame and a slim top bar** stay on screen (D31).

![CODE RED on the desktop](images/agent-code-red.png)

The colours, on every screen (V43): **Emergency is red**, **Urgent is orange**, **Can wait is blue**, and resolved is **green**.

- **Windows**: the bar reserves its own strip at the top of each monitor like a docked taskbar, so maximised windows fit below it. The frame, bar and takeover go over the taskbar and are put back every 3 s. The takeover takes the keyboard on the main monitor, and keys do nothing on it, so a stray Enter can't acknowledge.
- **macOS**: the bar floats below the menu bar. Alerts sit at the status-window level and the takeover at the screen-saver level, on every Space and over full-screen apps. No Accessibility permission is needed. The agent has no Dock icon.
- Times are **12-hour AM/PM** (D32).
- Alerts live in the agent's memory. A network drop keeps them; quitting loses them, and the next rule brings them back.

## What it reports (D48)

Only what the computer knows: that it's **online**, and whether **someone is using it** (input in the last 5 minutes and the screen unlocked; CoreGraphics on macOS, `GetLastInputInfo` and the input desktop on Windows). That feeds the "at a computer" condition on notification rules. Everything else about people comes from Home Assistant. Mic and camera aren't watched.

## Protocol (`crates/protocol`)

One WebSocket to `GET /ws/agent` on the hub's port, with the computer's token as `Authorization: Bearer` (a bad token gets 401 before the upgrade).

Hub → agent:

| Message | Fields |
|---|---|
| `welcome` | device ID, device name, person name |
| `snapshot` | every open incident, worst first: number, title, service, status, urgency (`emergency`, `urgent` or `low`), acked by me, created time. Sent on connect and after every change, never as a diff |
| `notify` | incident, style (`banner`, `popup`, `takeover`), sound, delivery number. For a Resolved rule (V59) the incident's status is `resolved` and the style a banner: the agent shows it green, without Ack, for a minute, and leaves it out of the tray |
| `close` | incident number: it was acknowledged or resolved, so close its alert. A takeover becomes the frame and bar while the incident stays open, only where it was shown as a takeover |
| `ping` | every 30 seconds; a connection silent for 90 seconds is dropped |

Agent → hub:

| Message | Fields |
|---|---|
| `hello` | version, OS, has Stream Deck |
| `presence` | in use (sent when it changes, and again after reconnecting) |
| `shown` | delivery number: the alert is on screen. The delivery is recorded as **sent** ("Shown on Dylan's Mac."); without it within 10 seconds, as **failed** (V34) |
| `ack`, `resolve` | incident number, done as the computer's person |
| `pong` | |

A newer connection with the same token replaces the older one, which is closed with code 4000; so is an unpaired computer's. The agent reconnects once, and a 401 then means "sign in again".

## Pairing (D47)

The agent's **Sign in** listens on a random loopback port and opens `<hub>/devices/link?name=…&os=…&port=…&state=…&challenge=…` in the browser, where `challenge` is the base64url SHA-256 of a random verifier. The person signs in to the hub, checks the name and presses **Pair this computer** (an admin can pick whose computer it is). The browser returns to `http://127.0.0.1:<port>/lockdown-callback?code=…&state=…` with a one-time code (5 minutes). The agent checks `state` and posts `{"code", "verifier"}` to `POST /devices/token` for its own token, which it keeps in the OS keychain. The hub keeps only the token's hash.

A paired computer is a **Desktop** contact method of its person, with three styles, so the default rules ("every desktop") reach it at once. **People › (person) › Pair a computer** explains the steps and lists that person's computers. Desktops can't be typed in. Deleting the contact method (**Unpair**) closes the connection and makes the token stop working.

## Building and running the agent

`crates/agent` isn't a default workspace member, so plain `cargo` commands and the hub's CI skip it. Build it on the computer it's for:

- **macOS**: install Xcode's command line tools (`xcode-select --install`), then `cargo build --release -p lockdown-agent`. The binary is `target/release/lockdown-agent`.
- **Windows**: install the Visual Studio Build Tools (C++ workload), then `cargo build --release -p lockdown-agent`. The binary is `target\release\lockdown-agent.exe`.

`https://` hub addresses need the default `tls` feature; for a plain-http hub on the LAN or tailnet, `--no-default-features` gives a smaller binary.

The **settings window** holds the hub's address (LAN or Tailscale name), **Sign in**, **Sign out** and **Start Lockdown when I sign in to this computer**. The last is held by the OS: a `Lockdown` value in the user's `Run` registry key on Windows, and `~/Library/LaunchAgents/com.lockdown.agent.plist` on macOS. It points at the binary that was running when it was ticked. The window opens by itself on first start and when the hub says "sign in again".

Settings and logs are in `~/Library/Application Support/Lockdown` or `%APPDATA%\Lockdown`: `settings.json` (hub address and device ID), `agent.log` (`LOCKDOWN_LOG=debug` for more) and `streamdeck.json`. The token is in the login Keychain (service "Lockdown", account "device-token") or Credential Manager (a generic credential named "Lockdown"). A rebuilt macOS binary is a new app to the Keychain, so choose **Always Allow** the first time it asks.

The agent also builds and runs on Linux for development, without a tray or sound and with the token in a file. Its tests run there: `cargo test -p lockdown-agent --no-default-features`.

## Stream Deck plugin (D56)

One **Status** key. It shows at a glance whether anything is open and opens the worst incident's sheet on the computer when pressed. There's no sign-in or setting: if the agent is running and signed in, the plugin works.

| State | The key shows |
|---|---|
| Nothing open | Green check, **ALL CLEAR** |
| An emergency or urgent incident is triggered | **Flashing** red or orange with the number triggered, **ACK NEEDED** |
| Only incidents that can wait are triggered | Blue with the number, **TRIGGERED** |
| Everything open is acknowledged | The worst colour with the number, **ACKED** |
| The agent isn't running | Grey dashed ring, **AGENT OFF** |
| The agent can't reach the hub | Grey dashed ring, **HUB OFFLINE** |

### Installing it

You need the agent running and signed in, and the **Stream Deck app 7.1 or later**. CI builds the installer on every change to `streamdeck/` on `main` and publishes it to the **`public`** S3 bucket with the `artifact-publish` plugin (`.woodpecker/streamdeck.yaml`): `lockdown/streamdeck/branch/main/com.lockdown.streamdeck.streamDeckPlugin` is the newest, and `lockdown/streamdeck/commit/<sha>/…` keeps each build. Double-click it; a newer build installs over the old one and keys stay where they are. Then drag **Lockdown › Status** onto the deck.

To build it yourself (Node 22.18+), in `streamdeck/`: `npm ci`, then `npm run pack` (or `pnpm install` and `pnpm run pack`).

### Troubleshooting

- **AGENT OFF**: check the Lockdown icon is in the menu bar or tray. The agent writes `streamdeck.json` (its local port and key) when it starts; if it's missing, restart the agent. The plugin looks again every few seconds, and at once when the key is pressed.
- **HUB OFFLINE**: the agent isn't connected; its tray says why.
- **Not in the action list**: quit and reopen the Stream Deck app, and check it's 7.1 or later.
- **Logs**: the plugin's are under `logs/` in its installed folder (`~/Library/Application Support/com.elgato.StreamDeck/Plugins/com.lockdown.streamdeck.sdPlugin/` or `%APPDATA%\Elgato\StreamDeck\Plugins\com.lockdown.streamdeck.sdPlugin\`).

### How it works

The agent listens on a random port on `127.0.0.1` and writes `{"port", "key"}` to `streamdeck.json`, readable only by the user. The plugin connects to `ws://127.0.0.1:<port>/?key=<key>` (a wrong key gets 401) and re-reads the file on every reconnect.

The agent sends `status` on connect and on every change: `online`, the counts of `triggered` and `acknowledged` incidents, the worst `colour` (among triggered incidents, or among acknowledged ones when none is triggered) and the `newest` incident's title. The plugin sends only `open_list`. The types are `DeckMessage` and `DeckCommand` in `crates/protocol/src/deck.rs`, mirrored in `streamdeck/src/protocol.ts`; `streamdeck/fixtures/status.json` is checked by both sides' tests, so change them together. The key is drawn as SVG and sent only when it changes; the only timer is the flash.

### Working on it

In `streamdeck/`, after `npm ci`: `npm run check` type-checks, `npm test` builds it and runs the unit tests and an end-to-end test against a fake Stream Deck app and a fake agent, and `npm run validate` checks the manifest with Elgato's validator. `npm run link` links the build into the Stream Deck app for trying it. Package scripts don't call `npm run`, so pnpm works too.

| File | What's in it |
|---|---|
| `src/plugin.ts` | Entry point: registers the key and starts the agent connection |
| `src/agent.ts` | Finds `streamdeck.json`, connects, reconnects |
| `src/actions.ts` | The Status key and what a press does |
| `src/model.ts` | What the key shows, worked out from the status (tested directly) |
| `src/keys.ts` | The key's images, as SVG |
| `src/board.ts` | The latest status and the flash timer |
