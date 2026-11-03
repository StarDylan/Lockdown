# User stories

Dylan is the admin. Sam is a made-up second household member with a Windows PC. Every story should be possible to test end to end once Phase 3 is done.

## 1. The fridge door didn't close (Level 3, `route=household`)
Rule "Fridge too warm": above 6 °C for 10 min, `severity=warning`. Repeats hourly.
- 6:42 PM The door is left slightly open.
- 7:03 PM The rule fires. Both iPhones get a time-sensitive push. Both computers show a toast. The lights don't change.
- 7:05 PM Sam acks and closes the door. Sam's repeats stop; Dylan still gets the hourly repeat until Dylan acks.
- 7:21 PM The fridge is back to 4.8 °C, Grafana resolves it, and its alerts disappear from the phones.

## 2. Dylan is missing a meeting (Level 3, `route=personal`, `person=dylan`)
Rule (proposed, see the roadmap's open questions): Dylan's calendar shows a meeting in progress, and Dylan's computer has been idle for 2 min (the agent's "in use" entity in HA). The mic isn't used (D48).
- 2:02 PM The rule fires. Dylan is at the Mac, so the toast appears there ("where you are") and the iPhone stays quiet. Sam isn't notified but can see it in the list.
- 2:03 PM Dylan sits down and joins the call, the computer is in use again, the rule resolves, and the alarm clears.

## 3. The printer is out of paper (Level 2, `route=desk-first`)
- 10:02 AM The rule fires. Dylan is active at the Mac; Sam's PC has been idle 40 min. Only Dylan's Mac shows a toast.
- 10:06 AM Sam sits down, so the toast also appears on Sam's PC (Follow).
- 10:10 AM Both walk away. 10:17 AM After 5 min idle and the 2-min settle, nobody is at a computer, so the chain falls through to phones at home, as quiet pushes.
- 10:40 AM Sam refills the tray and the rule resolves.

## 4. The washer finishes while nobody's home (Level 2, `route=home-wait`, `kind=event`)
- 1:10 PM The rule fires. Nobody is home, so the alarm waits ("waiting for someone home" in the list).
- 5:48 PM Sam arrives home. 5:50 PM After the settle, Sam gets "Washer finished 4 h 40 min ago".
- 5:52 PM Sam acks. It's an event, so the ack ends it.

## 5. The garage is open and Dylan is away (Level 3, `route=home`)
- 10:15 PM The garage has been open since 10:00 PM. Only Sam, who is home, is notified. Dylan sees it in the list.
- 10:17 PM Sam closes it from HA and the alarm resolves.

## 6. Sam's medication, with Dylan as backup (Level 3, `route=with-backup`, `person=sam`, `backup=dylan`)
- 9:00 AM Sam gets a push. 9:15 AM A repeat. 9:30 AM Step 2: Dylan is told.
- 9:34 AM Sam opens the pill box, the rule resolves, and it clears for both.

## 7. The freezer is dying at 2 AM (Level 4, `route=critical`)
- 2:14 AM A critical alert on Dylan's iPhone sounds through Sleep focus. The hallway lights flash amber.
- 2:16–2:22 AM Repeats every 2 min; Dylan sleeps through them.
- 2:24 AM Step 2, whoever's home, adds Sam. 2:25 AM Sam acks with the note "Going down to check it now", which cancels step 3.
- 2:26 AM Dylan acks. Dylan's Mac popup closes; the amber frame remains until resolved.
- 2:40 AM Sam presses All clear, reason Fixed, with details. 3:05 AM Grafana resolves it. 9:12 AM Dylan adds a note.

## 8. Smoke in the kitchen (Level 5, `severity=emergency`)
Rule checked every 10 s with no pending period. No route label is needed.
- 5:31:15 PM The rule fires. 5:31:16 PM All lights go red, every iPhone plays a critical alert, and both computers show the CODE RED takeover with sound.
- 5:31:40 PM Dylan clicks "I understand." The takeover closes, the red frame and bar stay, and Dylan's phone stops. Sam's PC is still in takeover.
- 5:32:10 PM Sam acks from the iPhone, and Sam's PC drops to the frame and bar.
- 5:38 PM The sensor clears. Frames and bars disappear, the lights go back to how they were, and its alerts disappear from the phones.

## 9. Defrosting the freezer, and a false alarm
- Saturday 10:00 AM Dylan silences "Freezer too warm" in Grafana for 3 h. Nothing fires.
- Tuesday 9:10 PM A dying sensor reports the fridge at 41 °C. 9:12 PM Dylan presses All clear with reason "False alarm", which creates a Grafana silence until the reading recovers.

## 10. Adding a new alarm, then a drill
- Dylan pairs a leak sensor in HA, and its data already flows to Grafana.
- In Grafana: a new rule, "Leak under sink", with `severity=critical` and `route=household`. Nothing else to set up.
- On the hub page: **Test alarm** at Level 4. Every device fires with a DRILL tag, and history records it as a drill.
- Later, a real leak while Dylan is at a café: the MacBook (on Tailscale) shows the popup at the same time as the iPhone.

## 11. End-of-day check with the Stream Deck
- 6:30 PM The status key is amber with "2". The two Alarm keys beside it show the freezer (ACKED · OTHERS: Sam acked it, still firing) and the backup (NEEDS ACK).
- Dylan presses the backup's key: its sheet opens on the Mac and the key says PRESS: ACK. Dylan presses it again to acknowledge. 7:10 PM Both resolve; the Alarm keys go blank and the status key turns green.

## 12. The alarm system itself breaks
- 4:00 AM The hub crashes and keeps failing to start (disk full). Mosquitto's last-will marks it offline, and HA pushes "Lockdown hub offline" directly to Dylan.
- 4:02 AM Grafana's "Hub heartbeat missing" rule emails Dylan through the existing email contact point.
- 7:40 AM Dylan frees space, the hub starts, reconciles active alerts from Grafana, and the agents reconnect.

## Scenario catalog
| Alarm | Route | Level | Data |
|---|---|---|---|
| Smoke or CO detected | household | 4 | HA smoke/CO sensors |
| Door opened while everyone is away | household | 4 | Door sensors + home/away |
| Power cut | household | 3 | UPS. Fridge, freezer and NAS alarms `depends` on it |
| Water leak | household | 3 | Leak sensors |
| Freezer above −12 °C | critical | 3 | Temperature |
| Fridge above 6 °C | household | 2 | Temperature |
| Garage door open after 10:00 PM | home | 2 | Garage door + time |
| Front door unlocked and nobody home | household | 2 | Lock + home/away |
| Missed meeting | personal | 2 | Calendar + computer in use (proposed) |
| Medication not taken by 9:00 AM | with-backup | 2 | Pill box contact sensor |
| NAS disk failing, backup failed | admin | 1 | Server metrics |
| Washer finished | home-wait | 1 | Smart plug power (`kind=event`) |
| Printer out of paper | desk-first | 1 | Printer status |
