# Levels and escalation

Three questions, three owners:

1. **How bad is it?** The Grafana rule's `severity` label: E, P-high, P-medium or P-low.
2. **Who gets it?** An **escalation policy** on the hub page (Escalation), picked by the rule's `policy` label.
3. **How is each person told?** Their own **notification rules** for that level (My rules).

This works like PagerDuty (D55).

## Levels (D55)

Set with the Grafana rule label `severity`. Each level has its own colour and shape on every screen.

| Level | `severity=` | Mark | Example | iPhone | Desktop | Lights |
|---|---|---|---|---|---|---|
| **E** Emergency | `e` | red stop sign | Smoke, CO, intrusion | Critical alert (sounds through silent mode and Focus) | Full-screen **CODE RED** takeover on every monitor with sound. After ack, a **red frame and red top bar** until resolved (D31) | Solid red until resolved |
| **P-high** High priority | `p-high` | orange triangle | Freezer failing, water leak | Critical alert | Hazard-striped popup. After ack, an **amber frame and bar** until resolved (P10) | Flashing amber |
| **P-medium** Medium priority | `p-medium` | amber diamond | Fridge above 6 °C | Time-sensitive push | A card in the corner until acknowledged (D59) | — |
| **P-low** Low priority | `p-low` | blue circle | NAS disk at 80% | Quiet (passive) push | A small card in the corner until acknowledged | — |

The levels were called P1, P2 and P3 until D63. Those and the older five-level names still parse, so existing rules keep working until they're edited: `p1` and `critical` are P-high, `p2` and `warning` are P-medium, `p3`, `notice` and `info` are P-low, and `emergency` is E. The short forms `high`, `medium` and `low` work too. Levels are stored as numbers, 4 (E) down to 1 (P-low). An alarm with a level Lockdown doesn't know, or an unknown `policy`, is still raised (as P-medium, or with Household) and its timeline says so.

## Alarm labels

| Label | Values | Meaning |
|---|---|---|
| `severity` | `e` `p-high` `p-medium` `p-low` | The level |
| `policy` | an escalation policy's label value | Who gets it. Defaults to `household`. An unknown value uses Household. The old `route` label works the same way |
| `person` | a hub person's ID | The person a personal alarm is for (`$person` in a layer) |
| `backup` | a hub person's ID | Their backup (`$backup` in a layer) |
| `kind` | `condition` (default), `event` | A condition ends on resolve or All clear. An event ends when someone acks it |
| `depends` | parent rule's `alertname` | Stays quiet while the parent is active, and is listed under it |

## Where alarms come from

| Source | How | For |
|---|---|---|
| **Grafana** | An alert rule with a `severity` label (the hub page's Guide) | Anything in your metrics, and rules that need history or quiet hours |
| **Home Assistant** | An automation made from the *Lockdown alarm from a state* or *from a number* blueprint, which publishes to MQTT (D62; Guide › Home Assistant) | Anything Home Assistant knows: a leak sensor, a door, a plant's soil moisture. No query to write |
| **Scripts** | `POST /api/v1/alarms` (D61; Guide › API) | Things neither can see |

All three become the same kind of alarm, with the same labels below.

## Escalation policies

A policy is a list of **layers**. Layer 1 is reached as soon as the alarm fires. Each layer names who to notify:

- **Everyone**
- **Admins** (the `lockdown-admin` group, D49)
- **Person on the alarm** (`$person`) or **their backup** (`$backup`)
- named people

and how long to wait for an acknowledgement before the next layer is reached as well. Admins edit policies on the Escalation page. Everyone can see them.

Ready-made policies (P49):

| `policy=` | Layers |
|---|---|
| `household` | Everyone |
| `personal` | Person on the alarm |
| `with-backup` | Person on the alarm · after 30 min, their backup |
| `admin` | Admins |
| `critical` | Admins · after 10 min, everyone |

## Notification rules

Everyone a layer reaches follows **their own** rules for the alarm's level, starting the moment they're reached. A rule is "after N minutes, **push my phone**" or "after N minutes, **show on my computers**" (every computer of theirs that's online, with the level's surface from the table above). Each person edits theirs on My rules. Admins can edit anyone's.

- Rules run **once each**. Nothing repeats beyond them, at any level.
- A person is reached **once per alarm**, even if a later layer names them again.
- The **first acknowledgement from anyone** stops everyone's remaining rules and cancels later layers.
- **Mark as triggered**, and the end of a **snooze**, start everyone's rules again from the beginning, and later layers follow with fresh timers.
- **Escalate now** reaches the next layer straight away.

Default rules, which each person starts with (P49):

| Level | Rules |
|---|---|
| E | right away: phone and computers · after 1 min: phone · after 3 min: phone |
| P-high | right away: phone and computers · after 5 min: phone · after 15 min: phone |
| P-medium | right away: phone and computers · after 30 min: phone |
| P-low | right away: phone and computers |

A push counts as sent only once Home Assistant has accepted it: a notify service that doesn't exist, or Home Assistant being away, is a failed delivery. So is a "computers" rule when none of the person's computers is online. One rule doesn't fall back to another, so add a phone rule if that matters. A person every notification to whom failed shows as **couldn't be told** on the alarm's page, with why, and the alarm's row on the list says so. If that's everyone, safety rule 5 takes over.

## Grafana's side (P50)

One notification policy, **Lockdown**, near the top of Grafana's tree, sends every alert with a Lockdown `severity` to one contact point, also called **Lockdown**. The hub writes it once. After that it's Dylan's to edit, and deleting it is respected.

**Quiet hours** are mute timings on that policy (P22's hub-side holding is gone). Grafana holds new alerts until the quiet hours end. Reconciliation skips muted alerts except E.

## Presence

Presence (home, awake, in a meeting, at a computer) still comes from Home Assistant and the agents (D45, D48). It shows on the People page and is published to HA, but it no longer decides who gets an alarm.

## Safety rules: no policy, rule or setting can break these

1. **A layer that reaches nobody goes to everyone.** For example, `personal` without a `person` label, or a person who was deleted.
2. **Every alarm shows in everyone's list**, whatever its policy (D25). Policies and rules decide who gets interrupted, not who can see it.
3. **CODE RED shows on every computer for any E alarm** that person hasn't acknowledged, from the alarm list, whatever their rules say.
4. **Drills are always labelled as drills** on every surface and in history.
5. **If nobody could be told, everyone is tried** (P56). When every notification an alarm has sent failed and none is still to come from anyone's rules, the hub tries every person's phone and computers, whatever the policy and their rules say, and again every minute for half an hour, until one gets through or someone acknowledges. The timeline records it ("Nobody could be told…", then "Got through to Dylan").
