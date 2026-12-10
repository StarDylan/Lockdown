# Web UI

The UI is **light mode only** and its layout follows PagerDuty's (V1). It's server-rendered with askama, htmx and SSE, in one binary with no JavaScript build step (V11). The look is set by the mockup in `mockup/`, and `crates/hub/static/app.css` grows from `mockup/style.css`.

## Rules for every page
- A white top nav: the logo, then **Incidents · Services · Escalation Policies · People · Integrations · Maintenance**, then search and the signed-in person's avatar.
- One brand colour (teal `#0e7c66`) for primary buttons and the active nav tab. Links are blue. Status badges are red (triggered), amber (acknowledged), green (resolved) and purple (drill). Priority chips are P1 dark red, P2 orange, P3 amber, P4 blue, P5 grey. Urgency is ▲ High in red, or ▼ Low in grey.
- Times are 12-hour: "Dec 10, 9:41 PM" with "14 min ago" under it.
- Lists update live over SSE, without moving what the person has ticked or scrolled to.
- Every action works without JavaScript too (plain forms), and htmx makes it in-page.
- Pages work on a phone. Tables collapse to cards under 720 px, because pushes open incident pages on iPhones.
- Admin-only controls are hidden from members, and the server checks them too.

## Pages

| Route | Page | Phase |
|---|---|---|
| `/` | Redirects to `/incidents` | 1 |
| `/incidents` | Summary tiles; filters (assigned to me / all; open, triggered, acknowledged, resolved, any; urgency; service; time); chips for active filters; table with checkboxes and bulk actions; paging (50 a page) | 1 (assigned to me, reassign, snooze and merge in 2) |
| `/incidents/{n}` | Header with badges and actions; alerts table; timeline with an add-note box; details, "who's been told" and source-data panels | 1 (who's been told in 2) |
| `/incidents/{n}/{action}` | A small sheet with a note box for acknowledge, resolve, un-acknowledge, reassign (a person or a policy), escalate, snooze (1, 4, 8 or 24 hours, or custom) and merge (pick the other open incidents) | 1 (the last four in 2) |
| `/incidents/act/{action}?n=…` | The same sheet for several incidents, from the list's bulk buttons | 2 |
| `/services` | Table: name, status (triggered or OK), open incidents, policy, integrations | 1 |
| `/services/new`, `/services/{id}/settings` | Name, description, default urgency, grouping window (and in phase 2, policy, severity mapping, trigger delay, ack timeout, auto-resolve) | 1 |
| `/services/{id}` | Header buttons **Trigger an alert**, **Start maintenance ▾** (1, 2, 4 or 24 hours) and **+ Add integration**. A banner shows a current maintenance window. Tabs: **Activity** (recent incidents and suppressed alerts), **Integrations** (each row has a **Setup guide** button, plus copy-paste examples for curl and Grafana), **Settings**, **Incidents**. The sidebar is read-only: a settings summary with an **Edit settings** button, and the severity mapping. No forms in the sidebar | 1 |
| `/services/{id}/integrations/new` | A card per kind (Grafana, Lockdown API, Events v2), each with an **Add** button; the key is shown once, with its setup steps. The Home Assistant card links to the connection instead, because HA's integration is added by itself | 1 (Home Assistant in 3) |
| `/integrations/{id}` | Setup guide: service, type, key hint, last alert and the steps, with the key left as a placeholder; admins get **New key** and **Delete** | 1 |
| `/services/{id}/trigger` | **Trigger an alert**: a form with every trigger API field (through this page or one of the service's integrations; trigger, acknowledge or resolve). Beside it, the same call as curl, Python, a Home Assistant `lockdown.trigger` action and JavaScript, updated as you type. Sending shows the API's answer and a link to the incident (V25) | 2 |
| `/escalation-policies`, `/escalation-policies/{id}`, `…/new`, `…/{id}/edit` | List; a policy's layers, the services using it and warnings; the layers editor (targets, delay, add and remove layers, repeat). Admin only for changes | 2 |
| `/people`, `/people/{id}` | List; a person's rules by urgency, contact methods, "right now" presence, policies they're on; tabs for Incidents, **Presence** (an HA entity and its "yes" states for home, awake and in a meeting, with the current state) and Notifications (their deliveries). A person edits their own rules and presence; admins can edit anyone's | 2 (Presence tab in 3) |
| `/people/{id}/rules/new`, `/people/{id}/rules/{rule}`, `/people/{id}/methods/new` | Rule form (urgency, delay, a contact method or "every phone"/"every desktop", style, repeat, conditions) and contact-method form: a phone, notify service or script picked from what HA found, or typed in; desktops come only from pairing | 2 (picking from HA in 3) |
| `/people/{id}/pair`, `/devices/link` | Pair a computer: how to start from the agent, and the person's computers with whether they're online and in use; the page the agent opens to confirm pairing (admins pick whose computer it is) | 4 |
| `/people/{id}/tokens` | API tokens for the scripts API: make one (only for yourself), shown once with curl examples; the list with when each was last used; Revoke. Admins can see and revoke anyone's | 5 |
| `/integrations` | A **Home Assistant** card (Connected, Not connected or Not set up; versions; what HA found; admins get **Connect Home Assistant** or **New connection token**, and **Disconnect**), then every integration across services, and the last nightly backup at the bottom | 1 (HA connection in 3, backups in 5) |
| `/integrations/home-assistant/connect` (POST) | The one-time connection token, with the HACS and HA setup steps | 3 |
| `/maintenance`, `/maintenance/new` | Current and planned windows, each with **End** (or **Delete** if it hasn't started); plan a window for some services with a start and end | 2 |
| `/sign-in`, `/auth/callback`, `/sign-out` | OIDC (D46) | 1 |

## Live updates
`GET /events` is an SSE stream of `changed` events carrying the incident number. Pages re-fetch the parts they show (`/incidents?partial=table`, `/incidents/{n}?partial=timeline`, and so on) with htmx. A badge in the nav counts the triggered incidents everywhere, and the tab title shows "(3) Incidents · Lockdown".
