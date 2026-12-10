# Model and lifecycle (v2)

The words follow PagerDuty's, so anyone who has used it already knows them.

## Objects

| Object | What it is | Key fields |
|---|---|---|
| **Person** | Someone who signs in and can be notified | name; OIDC subject; admin (from the `lockdown-admin` group at each sign-in); HA person entity (phase 3) |
| **Service** | Something that can break, e.g. Home Safety, Appliances, Homelab | name, description, escalation policy, default urgency, severity mapping, grouping window, trigger delay, auto-resolve, ack timeout |
| **Integration** | One way into a service, with its own key | service, name, kind (`api`, `events_v2`, `grafana`, `home_assistant`), key (stored hashed), last event time |
| **Alert** | One problem a source reported, identified by its dedup key | service, integration, incident, dedup key, title, severity, details (JSON), links, status (triggered / resolved), event count, first and last event times |
| **Incident** | What people act on. It holds one or more alerts | number (`#1042`), service, title, status, urgency, priority, assignees, drill flag, created / acknowledged / resolved times |
| **Log entry** | One line of an incident's timeline | incident, time, kind, person (if a person did it), text, detail |
| **Escalation policy** | Who to assign, in layers (phase 2) | layers: targets and a delay; repeat count |
| **Contact method** and **notification rule** | How one person is told (phase 2) | see `notifications.md` |
| **Maintenance window** | A time when a service opens no incidents (phase 2) | services, start, end |

Incident numbers are sequential and never reused. IDs in URLs are the number: `/incidents/1042`.

## Urgency and priority (V6)

- **Urgency** is **high** or **low**. It picks which of a person's notification rules run.
- **Priority** is **P1** (worst) to **P5**, or none. It's for triage and sorting and doesn't change who gets told.

Where an alert's urgency and priority come from, first match wins:
1. `urgency` / `priority` in the event.
2. The event's `severity`, through the service's **severity mapping**:

   | Severity | Urgency | Priority |
   |---|---|---|
   | `critical` | high | P2 |
   | `error` | high | P3 |
   | `warning` | low | P4 |
   | `info` | low | P5 |

   These are the defaults. Each service can edit them (phase 2).
3. The service's **default urgency**, with no priority.

When an alert joins an incident, the incident takes the higher urgency and the higher priority of the two, and the timeline says so. People can change both on the incident page.

## Events, dedup and grouping

Every event names an action: `trigger` (the default), `acknowledge` or `resolve`.

**trigger**
1. Dedup keys are per service. If the service has a **triggered** alert with this key, that alert is updated: its event count and last event time go up. If the new title, severity or details differ, they replace the old ones and the timeline notes it. No one is notified again.
2. Otherwise a new alert is created. Without a dedup key, the hub makes one up and returns it.
3. During a maintenance window, the alert is recorded as **suppressed** and opens no incident (phase 2).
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
| Change urgency / priority | anyone | logged |
| Reassign | anyone | replaces the assignees with a person or a policy; an acknowledged incident goes back to triggered (V26) |
| Escalate | anyone | reaches the next layer now; an acknowledged incident goes back to triggered (V26). Refused at the last layer |
| Snooze | anyone, only while acknowledged | back to triggered after 1 h, 4 h, 8 h, 24 h or a custom time (phase 2) |
| Merge | anyone | moves the other incidents' alerts into the first one and resolves the rest as "merged into #N" (phase 2) |

Every action can carry an optional note. The list page can acknowledge, resolve, snooze, reassign, escalate and merge several incidents at once.

## Drills (V15)

**Start a drill** on the Incidents page opens an incident on a chosen service with urgency, priority and a title. It behaves like any other incident. Its title starts with "DRILL:", it has a Drill badge, and every notification it sends says DRILL.

## The timeline

Every change is a log entry: triggered (and through which integration), alert added, alert updated, alert resolved, urgency or priority changed, assigned, notified (person, contact method, the rule, the result), escalated, acknowledged, un-acknowledged, snoozed, note, resolved (by whom or what), merged. Times are shown as 12-hour clock times.
