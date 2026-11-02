# Alarm lifecycle and actions (D16, D17, D18, D27)

Alarms follow PagerDuty's model.

```
            Acknowledge                      All clear / Grafana resolves
 TRIGGERED ─────────────▶ ACKNOWLEDGED ────────────────────────────────▶ RESOLVED
     ▲   ◀─────────────────────  │                                          │
     │   Mark as triggered,      │                                          │
     │   snooze ends, ack timeout│                                          │
     │                                                                      │
     └───────────── Reopen (only after All clear, if Grafana still fires) ──┘
 TRIGGERED can also go straight to RESOLVED.
```

- **Alarm state** belongs to the alarm. **Acks** are also recorded per person: a person's ack stops their own repeats (D16), and an ack on any of a person's devices counts for all of them (D18).
- *Acknowledged* means at least one person has acked.

## Actions
| Action | Allowed when | Effect | Note |
|---|---|---|---|
| **Acknowledge** | Triggered, or acked by someone else but not you | Stops your repeats. The first ack cancels later escalation steps. Closes your CODE RED takeover and leaves the frame and bar | Optional |
| **Mark as triggered** (unack) | Acknowledged | Clears every ack. Repeats resume for everyone already notified. Escalation continues from the current step with fresh timers. Full alerts return, including the CODE RED takeover | Optional reason |
| **Snooze** | Acknowledged | Stays acked for 1 h, 4 h or until 8 AM, then becomes Triggered automatically | Optional |
| **Escalate now** | Triggered or Acknowledged | Runs the next step immediately | Optional |
| **All clear** (resolve) | Any active alarm | Resolves it everywhere and creates a Grafana silence until the source recovers | **Reason required** (P12): Fixed / False alarm / Planned work / Duplicate / Other. Details optional |
| **Reopen** | Resolved by All clear while Grafana still fires | Removes the silence. Triggered again from step 1 | Optional reason |
| **Add note** | Any time, including after resolution | Adds to the timeline only | The note |

Automatic changes, also recorded in the timeline: Grafana resolved, ack timeout, snooze ended, step escalated, level raised, alarm rerouted by Follow.

## Confirmation sheets
Every action opens a sheet that:
- states exactly what will happen, e.g. "Your repeats stop. Step 3 (Everyone, due at 2:34 AM) is cancelled. Sam keeps getting repeats until Sam acks."
- has a note box (or the required reason chips for All clear)
- confirms with Enter and cancels with Esc

| Place | How confirmation works |
|---|---|
| Hub page | Every action, with the full sheet |
| Desktop agent | The same sheet as a small native window, opened from the tray list, a popup or the red/amber bar |
| CODE RED screen | The takeover itself is the confirmation, with an optional note box above **"I understand."** |
| iPhone push | **Acknowledge** acks instantly. **Ack with note** opens the iOS text box. Every other action opens the hub page |
| Stream Deck | Pressing an alarm key opens the sheet on that computer through the agent. Press again, or Enter, to confirm |

**Emergencies stay fast:** the quickest paths (iPhone Acknowledge, "I understand.") need no typing, and notes can be added later.

## Timeline
Each alarm has a timeline built from the `alarm_events` and `deliveries` tables. Example:

- 2:14 AM: Triggered. Step 1: Dylan.
- 2:24 AM: Step 2: whoever's home (adds Sam).
- 2:25 AM: **Sam acknowledged** from iPhone: "Going down to check it now."
- 2:26 AM: **Dylan acknowledged** from Mac.
- 2:40 AM: **Sam: All clear, Fixed.** "Door was ajar behind the ice tray…"
- 3:05 AM: Grafana resolved. Silence removed.
- 9:12 AM: **Dylan added a note:** "Buying a door alarm for the freezer."
