# Lockdown v2

A rewrite of Lockdown as its own PagerDuty-style incident system: services, integrations with a friendly trigger API (and a PagerDuty Events v2-compatible endpoint), escalation policies, incidents, and each person's notification rules. Grafana and Home Assistant are just sources and contact methods. The UI is light mode only and follows PagerDuty's layout. Read [`decisions.md`](decisions.md) first.

Status: **mockup stage (V12).** Open the pages in `mockup/` in a browser:

| Page | Shows |
|---|---|
| [`mockup/incidents.html`](mockup/incidents.html) | The incidents list: summary tiles, status and urgency filters, bulk actions, and where each incident came from |
| [`mockup/incident.html`](mockup/incident.html) | One incident: its grouped alerts, the timeline of who was notified and how, and details |
| [`mockup/service.html`](mockup/service.html) | A service: its integrations and keys, copy-paste trigger examples (curl, Home Assistant, Grafana), and severity mapping |
| [`mockup/person.html`](mockup/person.html) | A person: notification rules by urgency, contact methods including Home Assistant notifiers and scripts, and live presence |
