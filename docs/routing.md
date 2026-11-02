# Levels and routing

## Levels (D13)
Set with the Grafana rule label `severity`.

| Level | `severity=` | Example | iPhone | Desktop | Lights |
|---|---|---|---|---|---|
| 1 Info | `info` | Backup finished | — | — | — |
| 2 Notice | `notice` | NAS disk at 80% | Quiet (passive) push | Small toast, only when routed to desktop | — |
| 3 Warning | `warning` | Fridge above 6 °C | Time-sensitive push | Toast | — |
| 4 Critical | `critical` | Freezer failing, water leak | Critical alert (sounds through silent mode and Focus), repeats until acked | Hazard-striped popup; after ack, an **amber frame and bar** until resolved (P10) | Flashing amber |
| 5 Emergency | `emergency` | Smoke, CO, intrusion | Critical alert to everyone, every minute | Full-screen **CODE RED** takeover on every monitor with sound; after ack, a **red frame and red top bar** until resolved (D31) | Solid red until resolved |

## Alarm labels (P3)
| Label | Values | Meaning |
|---|---|---|
| `severity` | `info` `notice` `warning` `critical` `emergency` | Level 1–4 |
| `route` | the name of a route | Which Grafana policy (escalation recipe) to use. Defaults to `household` |
| `person` | a hub person's ID | The person a personal alarm is for (`$person` in chains) |
| `backup` | a hub person's ID | The backup for `with-backup` (`$backup` in chains) |
| `kind` | `condition` (default), `event` | A condition ends on resolve or All clear. An event ends when someone acks it |
| `depends` | parent rule's `alertname` | Stays quiet while the parent is active, and is listed under it |

## Three layers
1. **Alarm rule** (Grafana): picks a route with its `route` label.
2. **Route** (a Grafana notification policy): *when*. Steps over time, delays, repeats, quiet hours and active hours. Each step is a sibling child policy with "continue matching", a group wait (the step's delay) and a repeat interval. The hub reads these definitions and runs the timers (P6).
3. **Target chain** (a hub chain, synced to Grafana as a contact point): *who and on which device*, worked out at the moment of sending.

## Building blocks (D26)
| Block | Options | Where |
|---|---|---|
| **Audience** | a named person · the person on the alarm (`$person`) · their backup (`$backup`) · a role (e.g. admin) · everyone | Chain |
| **Presence filter** | `home` · `away` · `at a computer` (input in the last 5 min and screen unlocked) · `awake` (by the person's awake entity in HA) · `free` (not in a meeting, by the person's meeting entity in HA) · none | Chain |
| **Channel** | `desktop` · `phone` · `all devices` · `where you are` (the computer being used, otherwise the phone) | Chain |
| **Fallback** | An ordered list of targets (audience + filter + channel). **The first target that matches anyone wins.** If none match: `wait` until someone does, `skip`, or `everyone` | Chain |
| **Steps and timing** | Step delay, repeat interval, quiet hours (mute timings), active hours | Grafana policy |
| **Escalation** | The next step runs if nobody has acked. A step can **raise** the level. The first ack stops later steps, and each person acks their own repeats. Optional **ack timeout**: an acked but unresolved alarm returns to Triggered after N hours | Grafana policy (steps), hub (raise and ack-timeout settings per route) |
| **Follow** | While an alarm is unacked, the chain is rechecked whenever presence changes. Newly matching people get it. If everyone who matched drops out, the chain moves to the next target. On by default | Hub |
| **Ending** | `kind=condition` or `kind=event` | Rule label |
| **Depends on** | `depends=<parent alertname>` | Rule label |

Presence changes must hold for **2 minutes** before an alarm is rerouted, so stepping away briefly doesn't bounce an alarm between devices.

**Quiet hours** (P22) are Grafana mute timings on a step's policy, or on its route's policy, which the steps inherit. While one is in effect (or, for active timings, while none is), the hub holds that step's deliveries, repeats and re-alerts below Level 5, and sends them when quiet hours end. The Routes page shows each step's timings.

## Ready-made chains (P8)
| Chain | Targets, in order | If nobody | Typical use |
|---|---|---|---|
| Everyone | everyone · all devices | — | Household alarms |
| Person on the alarm | $person · where you are | everyone · phone | Missed meeting, reminders |
| Their backup | $backup · where you are | everyone · phone | Step 2 of `with-backup` |
| Admin | admin · where you are | everyone · phone | NAS, backups, network |
| Whoever's home | home · all devices → everyone · phone | — | Garage open at night |
| At a computer, else phones at home | desk · desktop → home · phone → everyone · phone | wait | Printer out of paper |
| Someone home, when they get there | home · phone | wait | Washer finished |
| Whoever's awake, else everyone | awake · all devices → everyone · all devices | — | Overnight Level 4 |

## Ready-made routes (P8)
Created once in Grafana's policy tree, under the Lockdown policy (P15). Repeat intervals come from the user stories; edit them in Grafana.

| `route=` | Steps | Repeats until acked |
|---|---|---|
| `household` | right away: Everyone | hourly |
| `personal` | right away: Person on the alarm | every 15 min |
| `with-backup` | right away: Person on the alarm · after 30 min: Their backup | every 15 min |
| `admin` | right away: Admin | hourly |
| `home` | right away: Whoever's home | every 30 min |
| `desk-first` | right away: At a computer, else phones at home | hourly |
| `home-wait` | right away: Someone home, when they get there | hourly |
| `critical` | right away: Admin · after 10 min: Whoever's home · after 20 min: Everyone, raised to Level 5 | every 2 min (every minute once at Level 5) |

Level 5 always repeats at least every minute (P21). Level 1 is listed but never delivered.

## Safety rules (P9): no route, chain or setting can break these
1. **Level 5 reaches everyone on every device.** Routes can add to it but never narrow it. Quiet hours, Focus, `wait` and `skip` don't apply.
2. **Level 4 and up never wait and are never skipped.** If a chain finds nobody, everyone's phones get it.
3. **When presence is unknown, assume the noisier answer.** Unknown home status counts as home. A computer whose agent is offline counts as not in use, so the alarm falls through to phones.
4. **Presence changes settle for 2 minutes** before an alarm is rerouted.
5. **Every alarm shows in everyone's list**, whatever its route (D25). Routing decides who gets interrupted, not who can see it.
6. **Drills are always labelled as drills** on every surface and in history.
