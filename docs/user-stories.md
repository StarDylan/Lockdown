# User stories

Dylan is the admin. Sam is a made-up second household member with a Windows PC. Unless a story says otherwise, both use the default notification rules (`routing.md`). Every story should be possible to test end to end.

## 1. The fridge door didn't close (P2, `policy=household`)
Rule "Fridge too warm": above 6 °C for 10 min, `severity=p2`.
- 6:42 PM The door is left slightly open.
- 7:03 PM The rule fires. Everyone is reached. Following their rules, both iPhones get a time-sensitive push and both computers show a card in the corner, which stays. The lights don't change.
- 7:05 PM Sam presses Ack on the PC's card and closes the door. Everyone's remaining notifications stop, including Dylan's 30-minute push. Dylan's card stays until Dylan acks too.
- 7:21 PM The fridge is back to 4.8 °C, Grafana resolves it, the cards go, and its pushes disappear from the phones.

## 2. Dylan is missing a meeting (P2, `policy=personal`, `person=dylan`)
Rule (proposed, see the roadmap's open questions): Dylan's calendar shows a meeting in progress, and Dylan's computer has been idle for 2 min (the agent's "in use" entity in HA). The mic isn't used (D48).
- Dylan has set his P2 rules to "right away: show on my computers; after 2 min: push my phone".
- 2:02 PM The rule fires. Only Dylan is reached: the card appears on the Mac. Sam isn't notified but can see it in the list.
- 2:03 PM Dylan sits down and joins the call, the computer is in use again, the rule resolves before the phone push, and the alarm clears.

## 3. The printer is out of paper (P3, `policy=household`)
- Sam has set his P3 rules to "show on my computers" only; Dylan keeps the default (phone and computers).
- 10:02 AM The rule fires. Dylan's Mac shows a card and his phone gets a quiet push; Sam's PC shows a card.
- 10:40 AM Sam refills the tray and presses Ack on the card. The rule resolves soon after.

## 4. The washer finishes (P3, `kind=event`)
- 1:10 PM The rule fires. Both phones get a quiet push.
- 5:52 PM Sam, home again, opens the push and acks. It's an event, so the ack ends it.

## 5. The garage is open at night (P2, `policy=critical`)
- 10:15 PM The garage has been open since 10:00 PM. Layer 1 is the admins: Dylan's phone and computers.
- 10:25 PM Nobody has acked, so layer 2 reaches everyone: Sam's rules start.
- 10:27 PM Sam closes it from HA and the alarm resolves.

## 6. Sam's medication, with Dylan as backup (P2, `policy=with-backup`, `person=sam`, `backup=dylan`)
- 9:00 AM Sam gets a push and a card. 9:30 AM Sam's own 30-minute push, and layer 2: Dylan is reached.
- 9:34 AM Sam opens the pill box, the rule resolves, and it clears for both.

## 7. The freezer is dying at 2 AM (P1, `policy=critical`)
- 2:14 AM A critical alert on Dylan's iPhone sounds through Sleep focus. The hallway lights flash amber.
- 2:19 AM Dylan's 5-minute rule pushes again; Dylan sleeps through it.
- 2:24 AM Nobody has acked, so layer 2 reaches everyone: Sam's critical alert sounds.
- 2:25 AM Sam acks from the iPhone. Everything still to come stops, Dylan's 15-minute push included.
- 2:26 AM Dylan acks on the Mac. The popup closes; the amber frame stays until it's resolved.
- 2:27 AM Sam writes in the alarm's note: "Going down to check it now."
- 2:40 AM Sam presses All clear (Fixed). 3:05 AM Grafana resolves it. 9:12 AM Dylan edits the note: "Door was ajar behind the ice tray. Buying a door alarm."

## 8. Smoke in the kitchen (E, `severity=e`)
Rule checked every 10 s with no pending period. No policy label is needed.
- 5:31:15 PM The rule fires. 5:31:16 PM All lights go red, every iPhone plays a critical alert, and both computers show the CODE RED takeover with sound, covering the whole screen, taskbar included.
- 5:31:40 PM Dylan clicks "I understand." The takeover closes, the red frame and bar stay, and nobody's 1- or 3-minute pushes are sent. Sam's PC is still in takeover: Sam hasn't acked.
- 5:32:10 PM Sam acks from the iPhone, and Sam's PC drops to the frame and bar.
- 5:38 PM The sensor clears. Frames and bars disappear, the lights go back to how they were, and its alerts disappear from the phones.

## 9. Defrosting the freezer, and a false alarm
- Saturday 10:00 AM Dylan silences "Freezer too warm" in Grafana for 3 h. Nothing fires.
- Tuesday 9:10 PM A dying sensor reports the fridge at 41 °C. 9:12 PM Dylan picks "False alarm" beside All clear and presses it. That creates a Grafana silence until the reading recovers. The Undo bar would bring it back.

## 10. Adding a new alarm, then a drill
- Dylan pairs a leak sensor in HA, and its data already flows to Grafana.
- In Grafana: a new rule, "Leak under sink", with `severity=p1`. Nothing else to set up.
- On the hub page: **Test alarm** at P1. Everyone's rules fire with a DRILL tag, and history records it as a drill.
- Later, a real leak while Dylan is at a café: the MacBook (on Tailscale) shows the popup at the same time as the iPhone.

## 11. End-of-day check with the Stream Deck
- 6:30 PM The status key is amber with "2": the freezer (Sam acked it, still firing) and the backup.
- A P1 fires: the key flashes red, **ACK NEEDED**. Dylan presses it, the alarm's sheet opens on the Mac, and he presses Ack.
- 7:10 PM Everything resolves and the key turns green, **ALL CLEAR**.

## 12. The alarm system itself breaks
- 4:00 AM The hub crashes and keeps failing to start (disk full). Mosquitto's last-will marks it offline, and HA pushes "Lockdown hub offline" directly to Dylan.
- 4:02 AM Grafana's "Hub heartbeat missing" rule emails Dylan through the existing email contact point.
- 7:40 AM Dylan frees space, the hub starts, reconciles active alerts from Grafana, and the agents reconnect.

## Scenario catalog
| Alarm | Policy | Level | Data |
|---|---|---|---|
| Smoke or CO detected | household | E | HA smoke/CO sensors |
| Door opened while everyone is away | household | E | Door sensors + home/away |
| Power cut | household | P1 | UPS. Fridge, freezer and NAS alarms `depends` on it |
| Water leak | household | P1 | Leak sensors |
| Freezer above −12 °C | critical | P1 | Temperature |
| Fridge above 6 °C | household | P2 | Temperature |
| Garage door open after 10:00 PM | critical | P2 | Garage door + time |
| Front door unlocked and nobody home | household | P2 | Lock + home/away |
| Missed meeting | personal | P2 | Calendar + computer in use (proposed) |
| Medication not taken by 9:00 AM | with-backup | P2 | Pill box contact sensor |
| NAS disk failing, backup failed | admin | P3 | Server metrics |
| Washer finished | household | P3 | Smart plug power (`kind=event`) |
| Printer out of paper | household | P3 | Printer status |
