# Alarm lifecycle and actions (D17, D18, D55, D57, D58)

Alarms follow PagerDuty's model.

```
            Ack                              All clear / Grafana resolves
 TRIGGERED ─────────────▶ ACKNOWLEDGED ────────────────────────────────▶ RESOLVED
     ▲   ◀─────────────────────  │                                          │
     │   Mark as triggered,      │                                          │
     │   snooze ends             │                                          │
     │                                                                      │
     └──── Reopen / Undo (only after All clear, if Grafana still fires) ────┘
 TRIGGERED can also go straight to RESOLVED.
```

- **Alarm state** belongs to the alarm. **Acks** are also recorded per person: an ack on any of a person's devices counts for all of them, and CODE RED closes per person (D18).
- The **first ack from anyone** stops everyone's remaining notification rules and cancels later layers (D55). *Acknowledged* means at least one person has acked.

## Actions (D58)

The main path is **Ack, then All clear**: one big green button that's Ack while you haven't acked, then All clear. Each is one click, with **Undo** straight after. Everything else is under **More** and opens a short sheet that says what it will do first.

| Action | Where | Allowed when | Effect |
|---|---|---|---|
| **Ack** | Main | Triggered, or acked by someone else but not you | Stops every remaining notification and later layers. Closes your CODE RED takeover and leaves the frame and bar. Undo is Mark as triggered |
| **All clear** (resolve) | Main | Any active alarm | Resolves it everywhere and creates a Grafana silence until the source recovers (not for an alarm raised through the API, D61, which instead stays resolved until its script says it's over). The reason (P12: Fixed / False alarm / Planned work / Duplicate / Other) is a picker beside the button. Undo is Reopen |
| **Mark as triggered** (unack) | More | Acknowledged | Clears every ack. Everyone reached so far starts their rules again from the beginning. Later layers follow with fresh timers. CODE RED comes back |
| **Snooze** | More | Acknowledged | Stays acked for 1 h, 4 h or until 8 AM, then becomes Triggered automatically, as above |
| **Escalate now** | More | Triggered or Acknowledged, with a layer still to come | Reaches the next layer straight away |
| **Reopen** | More | Resolved by All clear while Grafana still fires (or a drill) | Removes the silence. Triggered again from layer 1 |

Automatic changes, also recorded in the timeline: Grafana resolved, snooze ended, layer reached, "has no notification rules for P-medium", "There's no escalation policy \"crtical\": using Household", and, when every notification failed, "Nobody could be told (Home Assistant is not connected). Trying everyone's phone and computers, and again every minute", then "Got through to Dylan" (safety rule 5).

## The note (D57)

Each alarm has **one note**, shown above its timeline. Anyone can double-click it to edit it at any time, even after the alarm has resolved (Ctrl+Enter saves, Esc cancels). Each change is kept in the timeline. No action asks for a note.

## Where you can act

| Place | How |
|---|---|
| Hub page | Ack and All clear on the alarm, Ack on each row of the list and on the CODE RED banner. The rest under More |
| Desktop agent | **Ack** on the corner card (P-low, P-medium) and on the hazard popup (P-high). The tray list, the card's Open and the red/amber bar open a small sheet with Ack and "More on the hub page" |
| CODE RED screen | **"I understand."** acks. Keys do nothing, so a stray Enter can't |
| iPhone push | **Ack** acks instantly. **Open** opens the alarm on the hub page |
| Stream Deck | The status key opens the most severe alarm's sheet on that computer (D56) |

## Timeline

Each alarm has a timeline built from the `alarm_events` and `deliveries` tables. Example:

- 2:14 AM: Triggered. Layer 1 (Admins): Dylan.
- 2:24 AM: Layer 2 (Everyone): Dylan and Sam.
- 2:25 AM: **Sam acknowledged** from iPhone.
- 2:27 AM: **Sam edited the note:** "Going down to check it now."
- 2:40 AM: **Sam pressed All clear (Fixed).**
- 3:05 AM: Grafana resolved. Silence removed.
- 9:12 AM: **Dylan edited the note:** "Door was ajar behind the ice tray. Buying a door alarm."
