# Clients (v2)

The desktop agent and the Stream Deck plugin are kept (V2). They change only where v2's model is different. Their resource budget, sign-in (D47), look (D54) and the localhost-only Stream Deck socket all stay as v1 describes them in `../desktop-agent.md` and `../streamdeck.md`.

## What changes

| v1 | v2 |
|---|---|
| Alarms with a level (E, P-high, P-medium, P-low) | **Incidents** with an urgency (high, low), a priority (P1 to P5 or none) and a number |
| The level picked the alert style | **The person's notification rule picks the style** (banner, popup or takeover) per contact method (V7) |
| Every alarm was sent to every agent | **Every open incident is still listed** in the tray, but an alert is shown only when a rule sends one to that computer |
| Ack only | Ack, plus **Resolve** and **Open in browser** from the tray and the popup |
| Presence: in use, published to HA over MQTT | In use goes to the hub only, for "at a computer" conditions |

## Protocol (`crates/protocol`)

Hub → agent, over `GET /ws/agent` (the computer's token as `Authorization: Bearer`):

| Message | Fields |
|---|---|
| `welcome` | device ID, device name, person name |
| `snapshot` | every open incident, worst first: number, title, service, status, urgency, priority (`"P1"`…`"P5"` or none), drill, acked by me, created time. Sent on connect and after every change, never as a diff (P35) |
| `notify` | incident, style (`banner`, `popup`, `takeover`), sound (the siren, with a takeover), delivery number |
| `close` | incident number: it was acknowledged or resolved, so close its alert. A takeover becomes the frame and bar while the incident stays open (D31), only for incidents that were shown as a takeover here |
| `ping` | every 30 seconds; a connection silent for 90 seconds is dropped |

Agent → hub:

| Message | Fields |
|---|---|
| `hello` | version, OS, has Stream Deck |
| `presence` | in use (sent when it changes, and again after reconnecting) |
| `shown` | delivery number: the alert is on screen. The delivery is recorded as **sent** ("Shown on Dylan's Mac"); without it within 10 seconds, as **failed** |
| `ack`, `resolve` | incident number, done as the computer's person |
| `pong` | |

A newer connection with the same token replaces the older one, which is closed with code 4000; so is an unpaired computer's.

`Level` is gone from the protocol crate; `Urgency`, `Priority` and `Colour` replace it. The colours on every screen:

- **High urgency with P1 or P2** is red.
- **Any other high urgency** is orange.
- **Low urgency** is blue.
- **Resolved** is green.

## On the computer

- **The tray** lists every open incident (D25 still holds: everyone sees everything), worst first, with its priority, title, number and time, and "acknowledged" or "acknowledged by you". Picking one opens its sheet: **Acknowledge**, **Resolve**, **Open in browser** (the incident's hub page). The icon is the worst colour with the count in it.
- **An alert opens only when a rule sends one** to this computer, in the rule's style. A second rule for the same incident with a stronger style upgrades it. An alert stays until the incident is acknowledged (by anyone) or resolved: the hub's `close` and the next snapshot both close it. Banners and popups have **Ack**; popups also **Resolve**, **Open in browser** and **Hide** (the next alert for it brings it back). The takeover's **I understand.** acknowledges.
- The agent's own settings are only the hub's address, sign-in and starting at login. v1's toggles for toast and frame levels are gone: the rules decide.
- Alerts live in the agent's memory. A network drop keeps them; quitting the agent loses them, and the next repeat of the rule brings them back.

## Stream Deck

The status message (`deck.rs`, `streamdeck/fixtures/status.json`, checked by both sides) is now `online`, the counts of `triggered` and `acknowledged` incidents, the worst `colour` (among triggered incidents, or among acknowledged ones when none is triggered) and the `newest` incident's title. The key is grey when the agent or the hub is away, a green check when nothing is open, and otherwise the worst colour with the count, **flashing while a high-urgency incident is triggered**. Pressing it opens the worst incident's sheet on the computer.

## Pairing

The agent's **Sign in** starts the D47 flow (P34): it opens `/devices/link` on the hub, the person signs in and presses **Pair this computer** (an admin can pick whose computer it is), and the browser hands a one-time code (5 minutes) back to the agent's loopback port, which swaps it with its PKCE verifier at `POST /devices/token` for its own token. The hub keeps only the token's hash.

A paired computer is a **Desktop** contact method of its person, with three styles, so the default rules ("every desktop") reach it at once. **People › (person) › Pair a computer** explains the steps and lists that person's computers, online or not. Desktops can't be typed in; deleting the contact method (**Unpair**) unpairs the computer, closes its connection and makes its token stop working.
