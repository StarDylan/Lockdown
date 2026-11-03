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
- **OS events instead of polling**: screen lock, sleep and wake. Only idle time is polled, with a cheap system call every 30 s.
- **Presence is sent only when it changes.**
- **Audio device opened only while an alarm is sounding.** The sound is built into the binary.
- **Sleep**: close the connection; on wake, reconnect once and catch up.

## What it shows
| Level | Alert | After ack, until resolved |
|---|---|---|
| 1–2 | Native-style toast in a corner | — |
| 3 | Hazard-striped popup, on top, with **Acknowledge** | **Amber frame and bar** (P10, can be turned off per level) |
| 4 | **CODE RED** full-screen takeover on every monitor, pulsing, alarm sound, optional note box, **"I understand."** | **Red frame** around every monitor (ignores clicks) and a **slim red top bar**, e.g. "CODE RED · Smoke in the kitchen · acked by you 5:31 PM · active 6 min". Clicking the bar opens details (D31) |

- **Windows**: the bar reserves its own strip at the top of the screen like a docked taskbar (AppBar), so maximised windows fit below it.
- **macOS**: apps can't reserve screen space, so the bar floats below the menu bar and can collapse to a small red pill. The frame always stays. Drawing over full-screen apps needs the right window level and collection behaviour, plus Accessibility permission.
- **Tray list**: active alarms, with the icon showing the count in the colour of the highest level. Actions open the confirmation sheets. "Open hub page".
- **Settings window**: hub address (LAN or Tailscale name), "Sign in" (opens the OIDC provider in the browser; the hub then gives this computer its own long-lived token, D47), alert style per level.
- Times are shown in **12-hour AM/PM** (D32).

## What it reports (D48)
Only what the computer knows. Everything else about people comes from Home Assistant.

| Signal | macOS source | Windows source |
|---|---|---|
| Online | The agent's connection to the hub | Same |
| Someone is using it | Idle time (IOKit HID idle) + screen lock notifications | `GetLastInputInfo` + session lock notifications |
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
- **Talks only to the local agent**, over a localhost WebSocket. The port and key are in a file in the agent's config directory that only the user can read. There's no network request to the hub, no separate pairing and no login.
- **Keys**: a status key (green check, amber, or flashing red, with the active count; pressing it opens the tray list) and per-alarm keys (show the alarm; pressing opens the confirmation sheet, and pressing again confirms). Optional "Test alarm" and "All clear" keys.
- Redraws a key only when its alarm changes. Shows a grey "offline" icon if the agent isn't running.
- Elgato runs plugins in its own Node process; our script stays minimal and waits on events.
