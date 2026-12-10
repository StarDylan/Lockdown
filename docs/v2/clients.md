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

Hub → agent, over `GET /ws/agent`:

| Message | Fields |
|---|---|
| `welcome` | device ID, device name, person name |
| `snapshot` | every open incident: number, title, service, status, urgency, priority, drill, acked by me, created time |
| `notify` | incident, style (`banner`, `popup`, `takeover`), sound (bool), delivery ID |
| `close` | incident number (acknowledged or resolved: close its alert. A takeover becomes the red frame and bar while the incident stays open, as D31 says, and only for incidents that were shown as a takeover) |
| `ping` | |

Agent → hub:

| Message | Fields |
|---|---|
| `hello` | version, OS, has Stream Deck |
| `presence` | in use |
| `shown` | delivery ID (confirms the delivery) |
| `ack`, `resolve` | incident number |
| `pong` | |

`Level` in the protocol crate is replaced by `Urgency` and `Priority`. The colours on every screen:

- **High urgency with P1 or P2** is red.
- **Any other high urgency** is orange.
- **Low urgency** is blue.
- **Resolved** is green.

The Stream Deck status message (`deck.rs`, and `streamdeck/fixtures/status.json`) changes to match: a count of triggered and acknowledged incidents, the worst colour, and the newest incident's title.

## Pairing

The hub page's **People › (person) › Pair a computer** starts the D47 sign-in. A paired computer shows up as a **Desktop** contact method with three styles, and new people's default rules include it.
