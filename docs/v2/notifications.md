# Escalation and notifications (v2)

Two questions, as in PagerDuty:

1. **Who is responsible?** The service's **escalation policy** assigns people, layer by layer.
2. **How is each of them told?** Their own **notification rules** for the incident's urgency, sent to their **contact methods**.

There are no hard-wired safety rules (V8): what the policy and rules say is exactly what happens. Each page shows a warning where a setup would leave a high-urgency incident reaching nobody, e.g. a policy whose only person has no high-urgency rules.

## Escalation policies

A policy is a list of **layers** and a **repeat** count.

- Each layer has **targets** (named people, or **Everyone**) and an **escalate after** delay (1 to 1440 minutes, default 10).
- When an incident triggers (after any trigger delay), layer 1's targets are **assigned** and notified.
- If nobody acknowledges within the layer's delay, the next layer's targets are **added** to the assignees and notified. Earlier assignees stay assigned and their rules keep running (V14).
- After the last layer, the policy starts again from layer 1 as many times as **repeat** says (0 to 9, default 0). Then it stops, and the incident stays triggered and assigned.
- **Acknowledging stops everything**: escalation and every assignee's rules. Whoever acknowledges becomes the only assignee.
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
| **Script** | A Home Assistant `script.*` | run with the fields `incident`, `number`, `title`, `urgency`, `priority`, `service`, `url`, `drill` and `event` (`triggered`, `acknowledged` or `resolved`), so one script can flash the lights red and later put them back |

Contact methods from HA are picked from the list the integration reports (`homeassistant.md`), named after what HA calls them unless given a name. They can still be typed in, which is how they were added before HA was connected (V28).

## Notification rules

Each person has two lists of rules: **high urgency** and **low urgency**. A rule is:

| Field | Values |
|---|---|
| **When** | Immediately, or *N* minutes after they were assigned (0 to 1440) |
| **Contact method** and style | e.g. Mac · takeover, iPhone · critical push, Script: Flash kitchen lights red; or **every** desktop or phone the person has (V27) |
| **Repeat** | Never, or every *N* minutes until acknowledged (minimum 1) |
| **Only if** | Any of: home / away, awake / asleep, at a computer / not at a computer, in a meeting / not in a meeting. Each is checked when the rule is due. A rule whose condition is false is skipped and logged, and isn't retried; a repeating rule checks again at its next repeat |

New people get these defaults:

- **High urgency**: immediately, every desktop as a takeover and every phone as a critical push.
- **Low urgency**: immediately, every desktop as a banner, plus a quiet push if they're not at a computer.

### Presence

Each person's presence is set on their page's **Presence** tab. For each signal (home, awake, in a meeting), pick a Home Assistant entity and the states that count as "yes" (as in v1's D45). Left empty, "yes" is `home` for person and device tracker entities and `on` for the rest (`homeassistant.md`, "Presence"). **At a computer** comes from the desktop agents: yes if any of the person's paired computers is online and in use (input in the last 5 minutes, screen unlocked), no if none is, and unknown if they have no paired computer. A signal that isn't set up counts as unknown, and a rule that depends on an unknown signal runs anyway, and the timeline says so.

## Notifications going out

Each notification is a **delivery** with a result: sent, failed (with the reason), skipped (a condition was false) or not connected (an agent or HA was offline). Each one shows in the incident timeline and on the person's page.

- Pushes and desktop alerts carry the incident number, title, service, urgency and priority, and "DRILL" for drills.
- When an incident is acknowledged or resolved, desktops close its alert, its pushes are cleared by tag, and its scripts run again with `event` set to `acknowledged` or `resolved`.
- Acknowledge on a push or a desktop counts as that person acknowledging.

## Service timing settings

| Setting | Default | Effect |
|---|---|---|
| **Trigger delay** | 0 | Assign and notify only after this many minutes. If every alert resolves first, the incident resolves without anyone being told |
| **Grouping window** | 0 (off) | New alerts join an open incident created less than this long ago |
| **Ack timeout** | off | An acknowledged incident goes back to triggered after this long |
| **Auto-resolve** | off | Resolve after this long with no new events on any of its alerts |

## Maintenance windows

A window covers one or more services from a start to an end time. Events that arrive during it update or resolve existing alerts as usual, but new alerts are recorded as **suppressed** and open no incidents. Windows can be started from a service page ("for 1 hour") or planned on the Maintenance page.

## Timers

Every timer is a row in a `jobs` table (due time, kind, incident). A restart doesn't lose any of them: due jobs run once the hub is back. Each job checks that the incident is still in the state it expects before it acts, so a late or doubled job does nothing.
