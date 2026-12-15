# Escalation and notifications

Two questions, as in PagerDuty:

1. **Who is responsible?** The service's **escalation policy** assigns people, layer by layer.
2. **How is each of them told?** Their own **notification rules** for the incident's urgency, sent to their **contact methods**.

There are no hard-wired safety rules (V8): what the policy and rules say is exactly what happens. Each page shows a warning where a setup would leave an emergency reaching nobody, e.g. a policy whose only person has no Emergency rule that reaches a contact method.

## Escalation policies

A policy is a list of **layers** and a **repeat** count.

- Each layer has **targets** (named people, or **Everyone**) and an **escalate after** delay (1 to 1440 minutes, default 10).
- A layer can have an **Only if**, the same presence conditions as a rule (home, awake, at a computer, in a meeting), checked for each person when the layer is reached (V58). Only the people who match are assigned; the others are skipped, and the timeline says why. If someone's presence is **unknown**, the layer either **assigns them anyway** or **waits**: they're held and assigned as soon as their presence is known and matches, while the incident is still triggered. Either way the layer escalates after its delay, even if it assigned nobody.
- When an incident triggers (after any trigger delay), layer 1's targets are **assigned** and notified.
- If nobody acknowledges within the layer's delay, the next layer's targets are **added** to the assignees and notified. Earlier assignees stay assigned and their rules keep running (V14).
- After the last layer, the policy starts again from layer 1 as many times as **repeat** says (0 to 9, default 0). Then it stops, and the incident stays triggered and assigned.
- **Acknowledging stops everything**: escalation, every assignee's rules, and anyone or any rule waiting for presence. Whoever acknowledges becomes the only assignee. Resolving and reassigning also let go of what's waiting.
- **Un-acknowledge, ack timeout and the end of a snooze** put the incident back to triggered. Every current assignee's rules start again from the beginning, and the escalation clock restarts on the layer it had reached.
- **Escalate** reaches the next layer now. **Reassign** replaces the assignees with one person, or with a policy starting at its layer 1.
- A service with no policy assigns nobody. The incident still shows on the Incidents page, in the tray of every desktop and on the HA entities.

Every person and admin can see policies. Admins edit them.

## Contact methods

A **contact method** belongs to one person.

| Kind | Comes from | Styles or options |
|---|---|---|
| **Desktop** | A paired desktop agent (`clients.md`) | **banner** (corner card), **popup** (hazard-striped window), **takeover** (full-screen CODE RED on every monitor, with the siren). The agent confirms each one once it's on screen |
| **Push** | A Home Assistant `notify.mobile_app_*` service | **critical** (sounds through silent mode and Focus), **time-sensitive**, **quiet** (passive). Has Acknowledge and Open buttons. Cleared by tag when the incident resolves |
| **Notify** | Any other HA `notify.*` service (a TV, Alexa, a Matrix room…) | message only |
| **Script** | A Home Assistant `script.*` | run with the fields `incident`, `number`, `title`, `urgency`, `service`, `url` and `event` (`triggered`, `acknowledged` or `resolved`, or `resolved_notice` from a Resolved rule), so one script can flash the lights red and later put them back |

Contact methods from HA are picked from the list the integration reports (`homeassistant.md`), named after what HA calls them unless given a name. They can still be typed in, which is how they were added before HA was connected (V28).

## Notification rules

Each person has a list of rules for each urgency (V43): **Emergency**, **Urgent** and **Can wait**, and a fourth list, **Resolved**, for being told an incident has resolved (V59, below). They're edited in place on the person's page (V50). A rule is:

| Field | Values |
|---|---|
| **When** | Immediately, or *N* minutes after they were assigned (0 to 1440) |
| **Contact method** and style | e.g. Mac · takeover, iPhone · critical push, Script: Flash kitchen lights red; or **every** desktop or phone the person has (V27) |
| **Repeat** | Never, or every *N* minutes until acknowledged (minimum 1) |
| **Only if** | Any of: home / away, awake / asleep, at a computer / not at a computer, in a meeting / not in a meeting. Each is checked when the rule is due. A rule whose condition is false is skipped and logged, and isn't retried; a repeating rule checks again at its next repeat |
| **If Lockdown can't tell** | **Notify anyway** (the default), or **wait until it's known**: the rule is held, and runs once as soon as the person's presence is known and the condition is met, if the incident is still triggered and they haven't started over (V58). A repeat that comes round while it's held doesn't hold it twice |

New people get these defaults:

- **Emergency**: immediately, every desktop as a takeover and every phone as a critical push.
- **Urgent**: immediately, every desktop as a popup, plus a time-sensitive push if they're not at a computer.
- **Can wait**: immediately, every desktop as a banner, plus a quiet push if they're not at a computer.
- **Resolved**: every desktop as a banner, plus a quiet push if they're not at a computer.

### When an incident resolves (V59)

When an incident resolves, however it happens (every alert resolved by its source, the service's auto-resolve, or a person), the **Resolved** rules of everyone who was assigned to it or sent a notification about it run once, right away. The person who resolved it isn't told. Nobody is told about an incident that resolved before anyone was assigned (during its trigger delay), or one that was merged into another.

- **When** and **Repeat** don't apply, and a desktop always shows it as a **banner**: green, marked RESOLVED, with no Ack button, closing by itself after a minute.
- A push goes in the rule's style (quiet by default) with only an **Open** button, under the incident's tag so it replaces anything left. A notify service gets the title with "Resolved · Appliances · #1041". A script runs with `event` set to `resolved_notice`.
- **Only if** is checked as usual. If presence is unknown, the rule notifies anyway or, if it's set to wait, is skipped, since there's nothing left to wait for.
- Each one is a delivery like any other, so it shows in the timeline and on the person's page, and a failure counts in the health check.

### Presence

Each person's presence is set on their page's **Presence** tab. For each signal (home, awake, in a meeting), pick a Home Assistant entity and the states that count as "yes" (as in v1's D45). Left empty, "yes" is `home` for person and device tracker entities and `on` for the rest (`homeassistant.md`, "Presence"). **At a computer** comes from the desktop agents: yes if any of the person's paired computers is online and in use (input in the last 5 minutes, screen unlocked), no if none is, and unknown if they have no paired computer. A signal that isn't set up, or whose entity is `unknown` or `unavailable`, or any signal while Home Assistant is disconnected, counts as unknown. What happens then is chosen on each rule and policy layer: go ahead anyway (the timeline says so), or wait. Held people and rules are checked again every second, so they go out as soon as Home Assistant or an agent reports the signal; each wait shows in the timeline as **Waiting**, and the line that ends it says how long it waited.

## Notifications going out

Each notification is a **delivery** with a result: sent, failed (with the reason), skipped (a condition was false) or not connected (an agent or HA was offline). A rule waiting for presence has no delivery yet, only a **Waiting** line in the timeline. Each one shows in the incident timeline, where skipped and failed ones are marked in their own colour (V48), and on the person's page.

- Pushes and desktop alerts carry the incident number, title, service and urgency, e.g. "Emergency · Appliances · #1041".
- When an incident is acknowledged or resolved, desktops close its alert, its pushes are cleared by tag, and its scripts run again with `event` set to `acknowledged` or `resolved`. Then, for a resolve, the Resolved rules run.
- Acknowledge on a push or a desktop counts as that person acknowledging.

## Service timing settings

| Setting | Default | Effect |
|---|---|---|
| **Trigger delay** | 0 | Assign and notify only after this many minutes. If every alert resolves first, the incident resolves without anyone being told |
| **Grouping window** | 0 (off) | New alerts join an open incident created less than this long ago |
| **Ack timeout** | off | An acknowledged incident goes back to triggered after this long |
| **Auto-resolve** | off | Resolve after this long with no new events on any of its alerts |

## Maintenance windows

A window covers some services or **Everything** (every service, including ones added later), starting now or at a time, for a length (up to 30 days). Events that arrive during it update or resolve existing alerts as usual, but new alerts are **held back**: recorded on the window and opening no incidents. Windows can be started from a service page ("for 1 hour") or planned on the Maintenance page, and edited later; a window that has started keeps its start (V46).

## Timers

Every timer is a row in a `jobs` table (due time, kind, incident). A restart doesn't lose any of them: due jobs run once the hub is back. What's waiting for presence is a row in `held`, kept across restarts in the same way. Each job checks that the incident is still in the state it expects before it acts, so a late or doubled job does nothing.
