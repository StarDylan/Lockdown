# Lockdown v2

A rewrite of Lockdown as its own PagerDuty-style incident system: services, integrations with a friendly trigger API (and a PagerDuty Events v2-compatible endpoint), escalation policies, incidents, and each person's notification rules. Grafana and Home Assistant are just sources and contact methods. The UI is light mode only and follows PagerDuty's layout. Read [`decisions.md`](decisions.md) first.

Status: **phases 1 to 4 built** (the core hub, the trigger API, the incident pages, escalation and notification rules, the Home Assistant integration, and the desktop agent and Stream Deck); **phase 5, finishing, is next** ([`roadmap.md`](roadmap.md)). The desktop agent is still to be tried by hand on the Mac and the PC.

| Doc | What's in it |
|---|---|
| [`decisions.md`](decisions.md) | Every v2 decision (V1 onwards). **Read first** |
| [`architecture.md`](architecture.md) | Components, data flow, who owns what, network, environment, hub layout |
| [`model.md`](model.md) | Services, integrations, alerts, incidents; urgency and priority; dedup and grouping; states and actions; drills |
| [`api.md`](api.md) | The trigger API, the Events v2-compatible endpoint, and Grafana setup |
| [`notifications.md`](notifications.md) | Escalation policies, contact methods, notification rules, presence, timers, maintenance windows |
| [`homeassistant.md`](homeassistant.md) | The HACS integration: setup, connection, pushes, actions, entities |
| [`clients.md`](clients.md) | What changes for the desktop agent and Stream Deck |
| [`ui.md`](ui.md) | Page rules and routes |
| [`roadmap.md`](roadmap.md) | Phases, acceptance criteria, open questions |

The mockup sets the look. Open the pages in `mockup/` in a browser:

| Page | Shows |
|---|---|
| [`mockup/incidents.html`](mockup/incidents.html) | The incidents list: summary tiles, status and urgency filters, bulk actions, and where each incident came from |
| [`mockup/incident.html`](mockup/incident.html) | One incident: its grouped alerts, the timeline of who was notified and how, and details |
| [`mockup/service.html`](mockup/service.html) | A service: its integrations and keys, copy-paste trigger examples (curl, Home Assistant, Grafana), and severity mapping |
| [`mockup/person.html`](mockup/person.html) | A person: notification rules by urgency, contact methods including Home Assistant notifiers and scripts, and live presence |
