# Stream Deck plugin

Lockdown on your Stream Deck: a status key that shows at a glance whether anything is wrong, and a key for each active alarm that you can acknowledge with two presses (D30). The plugin lives in [`streamdeck/`](../streamdeck/).

It talks **only to the Lockdown desktop agent on the same computer** (D35). It never contacts the hub, and there's no sign-in, pairing or setting: if the agent is running and signed in, the plugin works.

![The keys](images/streamdeck-keys.png)

## What you need

- The **Lockdown desktop agent** running and signed in on that computer ([`desktop-agent.md`](desktop-agent.md) § Building and running, then [`install.md`](install.md) § 9).
- The **Stream Deck app 7.1 or later** (Elgato's software, on macOS 13+ or Windows 10+). It runs the plugin in its own copy of Node, so nothing else is needed.

## Install it

Do this on each computer with a Stream Deck (the Mac, the Windows PC, or both).

1. **Download the installer.** CI builds it on every change to `streamdeck/` on `main` and publishes it to S3 with the `artifact-publish` plugin from `StarDylan/Woodpecker-CI-Plugins` (`.woodpecker/streamdeck.yaml`), in the **`public`** bucket:
   - `lockdown/streamdeck/branch/main/com.lockdown.streamdeck.streamDeckPlugin` is always the newest build;
   - `lockdown/streamdeck/commit/<sha>/com.lockdown.streamdeck.streamDeckPlugin` keeps each build, in case you need to go back.

   The pipeline's *publish* step prints a link to it.
2. **Double-click the `.streamDeckPlugin` file.** The Stream Deck app asks to install it; say yes. A newer build installs over the old one, and your keys stay where they are.
3. In the Stream Deck app, find the **Lockdown** group in the action list on the right and drag keys onto your deck:
   - **Status**: one is enough.
   - **Alarm**: as many as you want alarms visible at once (three or four is plenty). They fill left to right, top to bottom, most severe alarm first. Spare ones stay blank.
   - **All clear** and **Test alarm**: optional.

That's it. Within a second the keys show the agent's state. If the status key says **AGENT OFF**, see [Troubleshooting](#troubleshooting).

### Building the installer yourself

If you'd rather not wait for CI, build it from the repository with Node.js 22.18 or later, using npm or pnpm. In the `streamdeck` folder:

```bash
pnpm install
```

```bash
pnpm run pack
```

(With npm: `npm ci`, then `npm run pack`.) That makes `com.lockdown.streamdeck.streamDeckPlugin` in the `streamdeck` folder; double-click it. Use `pnpm run pack` rather than running `streamdeck` yourself: the `streamdeck` command is installed inside the project, so it's only found from a package script (or as `pnpm exec streamdeck`).

## Using it

| Key | What it shows | When you press it |
|---|---|---|
| **Status** | Green check: all clear. Amber ring with a number: that many alarms active, none waiting on you. **Flashing red** with a number: a Level 4 or 5 alarm is waiting for your ack. Grey dashed ring: **AGENT OFF** (agent not running) or **HUB OFFLINE** (agent can't reach the hub) | Opens the confirmation sheet for the most severe alarm on screen |
| **Alarm** | One alarm: its level (`L1`–`L5`) on a band in the level's colour (hazard tape for Level 5), a yellow **DRILL** stamp for drills, the title, the time it fired, and **NEEDS ACK**, **ACKED** (by you), **ACKED · OTHERS** (someone else has) or **HELD** (quiet while the alarm it depends on is active) | First press opens its confirmation sheet on screen, and the key turns white with **PRESS: ACK**. Press again to acknowledge. If you've already acked, the second press says **PRESS: CLOSE** and closes the sheet |
| **All clear** | Green while anything is active, grey otherwise | Opens **All clear** for the most severe alarm on the hub page in your browser, where you pick the reason |
| **Test alarm** | Yellow **DRILL** | Opens **Settings › Test alarm** on the hub page, to start a drill |

Every action goes through a confirmation on screen, so a stray press never acknowledges or clears anything on its own. A press that can't reach the agent shows Stream Deck's alert triangle on the key.

Story 11 in [`user-stories.md`](user-stories.md) walks through an evening with it.

## Updating

Download the newest `com.lockdown.streamdeck.streamDeckPlugin` and double-click it (or pull the repository and build it again). It replaces the old plugin, and your keys stay where they are.

## Removing it

In the Stream Deck app: **Preferences › Plugins**, select **Lockdown**, then the **–** button (macOS) or **Uninstall** (Windows).

## Troubleshooting

**The status key says AGENT OFF.** The plugin can't find or reach the agent.
- Check the agent is running: the Lockdown icon is in the menu bar (macOS) or the system tray (Windows).
- The agent writes `streamdeck.json` (its local port and key) into its config folder when it starts: `~/Library/Application Support/Lockdown/` on macOS, `%APPDATA%\Lockdown\` on Windows. If that file is missing, restart the agent. The plugin looks for it every few seconds (up to every 30 s), so the keys come back by themselves; pressing any Lockdown key makes it look straight away.

**It says HUB OFFLINE.** The plugin is fine, but the agent isn't connected to the hub. The agent's tray menu says why ("Offline, retrying" or "Sign in again").

**Lockdown isn't in the action list after installing.** Quit and reopen the Stream Deck app. Check **Preferences › General** shows version 7.1 or later.

**Logs.** The plugin's log is in its installed folder, under `logs/`:
- macOS: `~/Library/Application Support/com.elgato.StreamDeck/Plugins/com.lockdown.streamdeck.sdPlugin/logs/`
- Windows: `%APPDATA%\Elgato\StreamDeck\Plugins\com.lockdown.streamdeck.sdPlugin\logs\`

It records each connection to the agent and why one failed. The agent's own `agent.log` is beside `streamdeck.json`.

## How it works

- **The connection:** the agent listens on a random port on `127.0.0.1` and writes `{"port", "key"}` to `streamdeck.json`, a file only your user can read. The plugin connects to `ws://127.0.0.1:<port>/?key=<key>`; a wrong key is refused. It re-reads the file on every reconnect, because the agent picks a new port and key each time it starts.
- **Messages:** the agent sends the whole status (online, every active alarm, which sheet is open) on connect and on every change. The plugin sends `press`, `open_list`, `open_all_clear` and `open_test_alarm`. The types are `DeckMessage` and `DeckCommand` in `crates/protocol/src/deck.rs`, mirrored in `streamdeck/src/protocol.ts`; `streamdeck/fixtures/status.json` is checked by tests on both sides so they can't drift apart.
- **Staying light:** the plugin only reacts to the agent's messages and to key presses. Keys are drawn as SVG and sent to the deck only when their image changes, and the only timer is the status key's flash, which runs only while it's flashing.
- Decisions: D30, D35, P39 and P43–P46 in [`decisions.md`](decisions.md).

## Working on the plugin

In `streamdeck/`, after `npm ci` (or `pnpm install`; every command below works as `pnpm run …` too):

| Command | Does |
|---|---|
| `npm run check` | Type-checks |
| `npm test` | Builds the plugin, then runs the unit tests and an end-to-end test of the built plugin against a fake Stream Deck app and a fake agent |
| `npm run validate` | Checks `manifest.json` and its images with Elgato's validator |
| `npm run link` | Builds and links the folder into the Stream Deck app, so rebuilding updates it in place (then `npx streamdeck restart com.lockdown.streamdeck`). If it doesn't appear, run `npx streamdeck dev` once to turn on developer mode and restart the Stream Deck app |
| `npm run pack` | Builds the `.streamDeckPlugin` installer |
| `npm run images` | Redraws the default key images from `src/keys.ts` |

| File | What's in it |
|---|---|
| `src/plugin.ts` | Entry point: registers the four keys and starts the agent connection |
| `src/agent.ts` | The connection to the agent: finds `streamdeck.json`, connects, reconnects |
| `src/actions.ts` | The four keys and what a press does |
| `src/model.ts` | What each key shows, worked out from the status (no Stream Deck code, so it's tested directly) |
| `src/keys.ts` | The key images, as SVG |
| `src/board.ts` | The latest status shared by all keys, and the flash timer |
| `com.lockdown.streamdeck.sdPlugin/` | `manifest.json` and images; `bin/plugin.js` is built into it |

CI runs `check`, `test` and `validate` on every change (`.woodpecker/streamdeck.yaml`); on `main` it also builds the installer, stamping the pipeline number as the plugin's build number, and publishes it to S3 with `artifact-publish` as above. Times on keys are 12-hour (D32), and the plugin must never talk to the hub directly.
