# Desktop agent and Stream Deck plugin

## Resource budget (D36)
| | Target |
|---|---|
| Idle memory | **under 15 MB** |
| Idle CPU | **about 0%**, event-driven, about 2 wake-ups a minute |
| Network | **1 connection** to the hub, a ping every 30 s, otherwise only real changes |
| Download | **under 10 MB**, one file |

The desktop agents don't run in CI (D43). The budget is checked by hand: leave the agent idle for 10 minutes on the Mac and the Windows PC and read memory, CPU and wake-ups from Activity Monitor and Task Manager (or Resource Monitor).

## How it stays light (P2)
- **No web view, Electron, Node or Python.** Tauri was dropped.
- **Tray and menu** use native OS controls (`tray-icon`/`muda`).
- **Windows are created only when needed and then destroyed**: the toast, hazard popup, CODE RED takeover, frame and bar, action sheets and settings, all drawn with **Slint**.
- **The hub pushes; the agent never polls it.** If the hub is down, it retries with growing gaps of up to 60 s.
- **One check every 30 s** reads idle time and the lock state together, with cheap system calls (P37). The same tick notices sleep: when far more wall-clock time has passed than the tick, the computer slept, and the agent reconnects at once and catches up instead of waiting for the dead connection to time out.
- **Presence is sent only when it changes.**
- **Audio device opened only while an alarm is sounding.** The CODE RED sound is two short WAVs built into the binary (about 380 KB) and played with `NSSound` or `PlaySound`.
- **The frame is four thin windows per monitor**, not one transparent full-screen window, so it costs kilobytes rather than a screen-sized buffer.

## What it shows
| Level | Alert | After ack, until resolved |
|---|---|---|
| 1 | Nothing (listed in the tray only) | — |
| 2–3 | Toast in a corner (top right on macOS, bottom right on Windows), gone after 15 s; each can be turned off in Settings | — |
| 4 | Hazard-striped popup, on top, with **Acknowledge**, **Ack with note…** and **Hide** | **Amber frame and bar** (P10, can be turned off in Settings) |
| 5 | **CODE RED** takeover on every monitor (D54), strobing, alarm sound, optional note box, **"I understand."** | **Red frame** around every monitor (ignores clicks) and a **slim red top bar**, e.g. "CODE RED · Smoke in the kitchen · acked by you 5:31 PM · active 6 min". Clicking the bar opens details (D31). Can't be turned off |

![CODE RED on the desktop](images/agent-code-red.png)

**CODE RED (D54)** takes its look from the reference Dylan gave: the screen goes dark red inside a thick red frame, "LOCKDOWN · THREAT LEVEL ALERT / CODE RED" in red at the top, the alarm on a full-width red band across the middle edged with moving red-and-black hazard tape, and an outlined **"I understand."** below. Faint scanlines run over the dark part; the frame and band pulse in time with the siren. Where the OS can draw the window see-through, the desktop shows only faintly through the dark part; otherwise it's solid. On Windows it covers the taskbar too. The sound is a slow sci-fi siren (public domain, from Owlish Media's Sound Effects Pack; see `crates/agent/assets/README.md`): it fades in over four whoops, then loops, one whoop (a quick rise, then a long fall) every 0.86 s. The takeover moves to the same beat: its reds brighten as each whoop rises and dim as it falls, and the hazard tape moves one stripe per whoop. A drill adds a yellow "THIS IS A DRILL" stamp.

It opens for every Level 5 alarm this person hasn't acked, straight from the alarm list, so it's back at once after a restart or reconnect (P38). Alt+F4 doesn't close it; acking does. Someone else's ack doesn't close yours (D18).

- **Windows**: the bar reserves its own strip at the very top of each monitor like a docked taskbar (AppBar), so maximised windows fit below it (below the taskbar instead, if that's docked at the top). The frame and CODE RED go over the taskbar, and every 3 s they're put back over it in case it was clicked. An agent that's killed (stopping `cargo run`, Task Manager) can't give its strip back, so Windows may keep an empty strip reserved until Explorer restarts or you sign out; the bar still takes the top and logs a warning. Docking and undocking are logged in `agent.log`.
- **macOS**: apps can't reserve screen space, so the bar floats below the menu bar and can collapse to a small red pill. The frame always stays. Alerts, the frame and the bar sit at the status-window level and CODE RED at the screen-saver level, on every Space and over full-screen apps (`canJoinAllSpaces`, `fullScreenAuxiliary`). No Accessibility permission is needed for that. The agent has no Dock icon (an accessory app).
- **Tray list**: the status ("Online as Dylan's Mac (Dylan)", "Offline, retrying", "Sign in again"), then active alarms, with the icon showing the count in the colour of the highest level (a gray ring when all is clear, a dashed one while offline). Picking an alarm opens its confirmation sheet. "Open hub page", "Settings…", "Quit Lockdown".
- **Confirmation sheet**: the alarm, an optional note and **Acknowledge** (or "You've acknowledged this" once you have), and "Open in hub page" for every other action (`alarm-lifecycle.md`). While the agent is offline an ack can't be sent, so the sheet, popup or takeover stays and says so.
- **Settings window**: hub address (LAN or Tailscale name), "Sign in" (opens the hub's link page in the browser; the hub then gives this computer its own long-lived token, D47), "Sign out" (forgets the token here; revoke it in the hub page's Settings › Desktop computers), the toggles above, and **Start Lockdown when I sign in to this computer**. That last one is held by the OS, not `settings.json`: a `Lockdown` value in the current user's `Run` registry key on Windows (it shows in Task Manager › Startup apps), and `~/Library/LaunchAgents/com.lockdown.agent.plist` on macOS. It starts the binary that was running when it was ticked, so after moving the binary, untick it, save, then tick it and save again. It opens by itself on first start and when the hub says "sign in again".
- Times are shown in **12-hour AM/PM** (D32).

## What it reports (D48)
Only what the computer knows. Everything else about people comes from Home Assistant.

| Signal | macOS source | Windows source |
|---|---|---|
| Online | The agent's connection to the hub | Same |
| Someone is using it | Idle time and the session's lock flag (CoreGraphics), every 30 s (P37) | `GetLastInputInfo` and whether the input desktop is Winlogon's, every 30 s |
| Alarms showing | What the agent has on screen (toast, popup, takeover, bar) | Same |

"Someone is using it" means input in the last 5 min and the screen unlocked. Mic and camera aren't watched.

The hub publishes these to Home Assistant as three MQTT discovery entities per computer, under an HA device named after the computer, so automations, VictoriaMetrics and Grafana see them through HA. State is retained on `lockdown/computer/<id>`; revoking a computer removes its entities.

| Entity | Says |
|---|---|
| `binary_sensor.lockdown_<id>_online` | The agent is connected to the hub |
| `binary_sensor.lockdown_<id>_in_use` | Someone is using it (off while offline) |
| `sensor.lockdown_<id>_alarms_showing` | How many alarms it has on screen; the `alarm_ids` attribute lists them |

A computer that connects counts as online but not in use until it says otherwise. A change to online or in use is a presence change like any other: Follow acts on it only after it has held for 2 minutes (safety rule 4), so a computer that drops off the network for a moment doesn't send everything to phones.

## Talking to the hub
One WebSocket to `/ws/agent` on the hub's port (LAN or Tailscale name), with the device token as `Authorization: Bearer`. The messages are in `crates/protocol`:

- **Hub → agent**: `welcome` (its id and name, and whose it is), `snapshot` (every active alarm, sent on connect and whenever the list changes; an alarm that drops out has resolved), `alert` (show this one, styled by level), `ping` every 30 s.
- **Agent → hub**: `hello` once (version, `macos`/`windows`, Stream Deck connected), `presence` and `showing` only when they change, `ack` (with an optional note), `pong`.
- Close code **4000** means another connection replaced this one or the computer was revoked. Reconnect once; a **401** then means "sign in again".

**Signing in (D47, P34):** the agent listens on a random loopback port and opens `<hub>/devices/link?name=…&os=…&port=…&state=…&challenge=…` in the system browser, where `challenge` is the base64url SHA-256 of a random verifier. After the person confirms, the browser lands on `http://127.0.0.1:<port>/lockdown-callback?code=…&state=…`. The agent checks `state`, posts `{"code", "verifier"}` to `/devices/token` and keeps the returned token in the OS keychain (macOS Keychain, Windows Credential Manager).

## Stream Deck plugin (D30, D35)
`streamdeck/`, built in Phase 4 with Elgato's SDK 3 (Stream Deck 7.1 or later; it runs in Stream Deck's own Node 24, P46).

- **Talks only to the local agent**, over a localhost WebSocket. The port and key are in a file in the agent's config directory that only the user can read. There's no network request to the hub, no separate pairing and no login.
- **The socket (P39):** the agent writes `streamdeck.json` (`{"port", "key"}`) to its config directory; the plugin connects to `ws://127.0.0.1:<port>/?key=<key>` (a wrong key gets 401), re-reading the file every time it reconnects, since the agent picks a new port and key each start. The agent sends `{"type":"status","online","alarms","sheet_for"}` on connect and on every change. The plugin sends `{"type":"press","alarm_id"}` (first press opens the sheet; a press while it's open acknowledges, or closes it if you already have), `{"type":"open_list"}` (opens the sheet for the most severe alarm: the tray menu can't be opened from code), `{"type":"open_all_clear","alarm_id"}` and `{"type":"open_test_alarm"}` (open the hub page, P44). The types are `DeckMessage` and `DeckCommand` in `crates/protocol`; `streamdeck/fixtures/status.json` is checked by tests on both sides.
- **Keys** (drawn as SVG, so they're sharp on every model):

| Key | Shows | Press |
|---|---|---|
| **Status** | Grey dashed ring "AGENT OFF" when the agent isn't running, or "HUB OFFLINE" with the count; a green check when all is clear; amber ring with the count while alarms are active; **flashing red** with the count while a Level 4 or 5 alarm waits for your ack (P45). Held alarms don't count | Opens the most severe alarm's sheet |
| **Alarm** | One active alarm: the level (`L5`) on a band in its colour (hazard tape for Level 5), DRILL stamp, the title, when it fired (12-hour) and NEEDS ACK, ACKED, ACKED · OTHERS or HELD. While its sheet is open: a white border and PRESS: ACK. Place as many as you like: they fill in reading order, most severe first (P43); spare ones are blank | Opens its sheet; press again to acknowledge |
| **All clear** (optional) | Green while something is active, grey otherwise | Opens All clear for the most severe alarm on the hub page, where you give the reason |
| **Test alarm** (optional) | Yellow DRILL | Opens Settings › Test alarm on the hub page |

- A press that can't reach the agent shows Stream Deck's alert triangle and retries the connection at once.
- **Light:** the plugin waits on the agent's messages and on key presses. A key is redrawn only when its image changes, the flash timer runs only while the status key flashes, and while the agent isn't running it checks for it again after 1 s, growing to every 30 s.

### Building and installing the plugin
In `streamdeck/`, with Node 22.18 or later: `npm ci`, then

- `npm run link` builds `com.lockdown.streamdeck.sdPlugin/bin/plugin.js` and links the folder into Stream Deck (restart Stream Deck if it doesn't appear), or
- `npm run pack` builds `com.lockdown.streamdeck.streamDeckPlugin`; double-click it on the Mac or the Windows PC to install.

Then drag **Lockdown › Status**, a few **Alarm** keys and, if you like, **All clear** and **Test alarm** onto the deck. Nothing else to set: the plugin finds the agent by itself. `npm test` builds the plugin and runs it against a fake Stream Deck app and a fake agent; `npm run check` type-checks; `npm run validate` checks the manifest; `npm run images` redraws the default key images. Its log is in the plugin folder's `logs/` (Stream Deck › Preferences › Plugins › Lockdown › Open folder).

## Building and running
The agent is `crates/agent`, a member of the workspace that isn't built by default, so `cargo test` and CI never touch it (D43). Build it on the computer it's for:

- **macOS**: install Xcode's command line tools (`xcode-select --install`), then `cargo build --release -p lockdown-agent`. The binary is `target/release/lockdown-agent`.
- **Windows**: install the Visual Studio Build Tools (C++ workload), then `cargo build --release -p lockdown-agent`. The binary is `target\release\lockdown-agent.exe`.

`https://` hub addresses need the default `tls` feature; on a plain-http hub (the usual LAN and tailnet setup) `--no-default-features` gives a smaller binary.

Settings and logs live in `~/Library/Application Support/Lockdown` or `%APPDATA%\Lockdown`: `settings.json`, `agent.log` (`LOCKDOWN_LOG=debug` for more) and `streamdeck.json`. The token is in the login Keychain (service "Lockdown", account "device-token") or in Credential Manager › Windows Credentials as a generic credential named "Lockdown", kept on this computer only (the first Windows builds named it "device-token.Lockdown"; it's moved over by itself). `agent.log` says at start whether a token was found. The hub address and this computer's id are in `settings.json`. A rebuilt macOS binary is a different app to the Keychain, so the first start after a rebuild asks to use the item: choose **Always Allow**.

The agent also builds and runs on Linux for development, without a tray or sound and with the token in a file. That's how it was tried against a real hub: a webhook from "Grafana" (curl), the agent on a virtual display, and acks through the Stream Deck socket.
