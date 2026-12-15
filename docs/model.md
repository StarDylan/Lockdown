# Model and lifecycle

The words follow PagerDuty's, so anyone who has used it already knows them.

## Objects

| Object | What it is | Key fields |
|---|---|---|
| **Person** | Someone who signs in and can be notified | name; OIDC subject; admin (from the `lockdown-admin` group at each sign-in); HA person entity (phase 3) |
| **Service** | Something that can break, e.g. Home Safety, Appliances, Homelab | name, description, escalation policy, default urgency, severity mapping, grouping window, trigger delay, auto-resolve, ack timeout |
| **Integration** | One way into a service, with its own key | service, name, kind (`api`, `events_v2`, `grafana`, `home_assistant`), key (stored hashed), last event time, expect an event every N hours (off by default) and heartbeat only (V61) |
| **Alert** | One problem a source reported, identified by its dedup key | service, integration, incident, dedup key, title, severity, details (JSON), links, status (triggered / resolved), event count, first and last event times |
| **Incident** | What people act on. It holds one or more alerts | number (`#1042`), service, title, status, urgency, assignees, created / acknowledged / resolved times |
| **Log entry** | One line of an incident's timeline | incident, time, kind, person (if a person did it), text, detail |
| **Escalation policy** | Who to assign, in layers (phase 2) | layers: targets, a delay and an optional presence condition (V58); repeat count |
| **Contact method** and **notification rule** | How one person is told (phase 2) | see `notifications.md` |
| **Maintenance window** | A time when a service opens no incidents (phase 2) | services, start, end |

Incident numbers are sequential and never reused, even after an incident is deleted. IDs in URLs are the number: `/incidents/1042`.

Anything here can be deleted, as if it never existed (V55). See "Deleting" below.

## Urgency (V43, V44)

Urgency says how bad an incident is, in three levels. It picks which of a person's notification rules run, colours the incident everywhere and sorts the list. There's no separate priority.

| Level | API value | Colour | Meant for |
|---|---|---|---|
| **Emergency** | `emergency` | red | Wake people up: smoke, water, a door open at night |
| **Urgent** | `urgent` | orange | Needs someone soon, but not at 3 AM if it can wait |
| **Can wait** | `low` | blue | Worth knowing about; handle it when convenient |

Resolved incidents are green. Where an alert's urgency comes from, first match wins:
1. `urgency` in the event.
2. The event's `severity`. These are PagerDuty Events v2's severities, which Grafana's PagerDuty contact point sends, and they map one fixed way:

   | Severity | Urgency |
   |---|---|
   | `critical` | Emergency |
   | `error` | Urgent |
   | `warning`, `info` | Can wait |
3. The service's **default urgency** (Urgent for a new service).

When an alert joins an incident, the incident takes the higher urgency of the two, and the timeline says so. People can change it on the incident page.

## Events, dedup and grouping

Every event names an action: `trigger` (the default), `acknowledge` or `resolve`.

**trigger**
1. Dedup keys are per service. If the service has a **triggered** alert with this key, that alert is updated: its event count and last event time go up. If the new title, severity or details differ, they replace the old ones and the timeline notes it. No one is notified again.
2. Otherwise a new alert is created. Without a dedup key, the hub makes one up and returns it.
3. During a maintenance window that covers the service (or Everything), the alert is recorded as **held back** on that window and opens no incident (phase 2, V46).
4. A new alert joins the service's newest **open** incident if that incident was created less than the service's **grouping window** ago (default 0 = never group). Otherwise it opens a new incident with the alert's title.

**acknowledge**: acknowledges the incident that holds the triggered alert with this key. If there isn't one, nothing happens, and the response says so.

**resolve**: resolves the alert with this key. When every alert in an incident has resolved, the incident resolves too, and the log names the source.

The same dedup key can trigger again after its alert has resolved. That makes a new alert.

## Incident states

```
            acknowledge            resolve
 triggered ────────────▶ acknowledged ──────▶ resolved (final)
     ▲  ╰────────────────────────────────────────▲
     │        un-acknowledge, ack timeout,        │ resolve
     ╰──────── snooze ends ◀──────────────────────╯
```

- **Triggered**: someone needs to look. Escalation and notification rules run.
- **Acknowledged**: someone is on it. Rules and escalation stop. An **ack timeout** (service setting) or the end of a **snooze** puts it back to triggered and notifies the current assignees again.
- **Resolved**: final, as in PagerDuty. If the problem comes back, a new incident opens. Resolving an incident resolves all of its alerts. A source that later sends `resolve` for one of them changes nothing.

## Actions on an incident

| Action | Who | Effect |
|---|---|---|
| Acknowledge | anyone signed in, a source, a phone button, a desktop | → acknowledged; stops rules and escalation |
| Un-acknowledge ("Mark as triggered") | anyone | → triggered; restarts the current assignees' rules |
| Resolve | anyone, a source | → resolved; resolves its alerts |
| Add note | anyone | a note in the timeline; the newest is shown in the list |
| Change urgency | anyone | logged |
| Edit a note | its writer only | marked edited (V47) |
| Reassign | anyone | replaces the assignees with a person or a policy; an acknowledged incident goes back to triggered (V26) |
| Escalate | anyone | reaches the next layer now; an acknowledged incident goes back to triggered (V26). Refused at the last layer |
| Snooze | anyone, only while acknowledged | back to triggered after 1 h, 4 h, 8 h, 24 h or a custom time (phase 2) |
| Merge | anyone | moves the other incidents' alerts into the first one and resolves the rest as "merged into #N" (phase 2) |
| Delete | admins, only once resolved | removes it with its alerts, timeline and notifications, as if it never happened (V55) |
| Delete a note | its writer only | removes it from the timeline (V55) |

Every action can carry an optional note. The list page can acknowledge, resolve, snooze, reassign, escalate and merge several incidents at once.

## Opening an incident by hand (V49)

**New incident** on the Incidents page (or a service's page) opens an incident on a chosen service with a title and an urgency, as the signed-in person. Its **Advanced** section sends it as an API event instead, through an integration if one is picked, with the API's other fields (action, dedup, severity, source, details, links) and the same call shown as code.

## The timeline

Every change is a log entry: triggered (and through which integration), alert added, alert updated, alert resolved, urgency changed, assigned, notified (person, contact method, the rule, the result; skipped and failed ones stand out, V48), escalated, acknowledged, un-acknowledged, snoozed, note, resolved (by whom or what), merged. Times are shown as 12-hour clock times.

## Deleting (V55, V56)

Deleting removes a thing as if it never existed: its rows, what hangs off them, and its audit lines. Nothing records the delete. Backups (V40) still hold a copy for up to 14 days.

| What | Who | Goes with it | Stays |
|---|---|---|---|
| Incident | admins, once resolved | alerts, timeline, notifications, timers, assignees | incidents merged into it (resolved, no longer pointing at it); its number is never reused |
| Service | admins, once its incidents are resolved | its incidents (as above), its alerts merged into other incidents, integrations and keys, held-back alerts, windows that covered only it | policies, people, windows that also covered other services |
| Maintenance window | anyone | the alerts it held back | — |
| Person | admins, not themselves | sign-ins, computers (they're disconnected), API tokens, contact methods, rules, presence, places in policy layers, assignments, notifications | timeline lines and notes, no longer linked to them |
| Note | its writer | — | — |

Integrations, escalation policies, contact methods, rules, computers and API tokens are deleted from their own pages, as before. A service or person has a confirm page that counts what goes; a service with incidents needs its name typed, and deleting more than 10 incidents at once needs their count typed (V56).
