# Web UI

The UI is **light mode only** and its layout follows PagerDuty's (V1). It's server-rendered with askama, htmx and SSE, in one binary with no JavaScript build step (V11). The look is set by the mockup in `mockup/`, and `crates/hub/static/app.css` grows from `mockup/style.css`; `lists.css` adds the row lists and urgency levels. The mockup still shows the old priority chips and tables, which V43 and V52 replaced.

## Rules for every page
- A white top nav: the logo, then **Incidents · Services · Escalation Policies · People · Integrations · Maintenance**, then the signed-in person's avatar, which opens a menu: **My profile**, **My notification rules**, **My escalation policies**, **API tokens** and **Sign out** (V51).
- One brand colour (teal `#0e7c66`) for primary buttons and the active nav tab. Links are blue. Status badges are red (triggered), amber (acknowledged) and green (resolved). Urgency (V43) is a chip: **Emergency** solid red, **Urgent** orange, **Can wait** blue; in lists it's also the colour of the row's left edge, and green once resolved.
- Times are 12-hour: "Dec 10, 9:41 PM" with "14 min ago" under it.
- Lists update live over SSE, without moving what the person has ticked or scrolled to. A **Live** badge (not a switch) says whether updates are arriving, or **Reconnecting…**.
- Every action works without JavaScript too (plain forms), and htmx makes it in-page.
- Pages work on a phone, because pushes open incident pages on iPhones. Lists are rows (V52) that rearrange under 720 px rather than tables that scroll sideways.
- A choice of **Everything** or **Everyone** next to single choices clears them when ticked, and ticking one clears it (V46).
- Admin-only controls are hidden from members, and the server checks them too.

## Pages

| Route | Page | Phase |
|---|---|---|
| `/` | Redirects to `/incidents` | 1 |
| `/incidents` | Summary tiles; filters (assigned to me / all; open, triggered, acknowledged, resolved, any; urgency; service; time); chips for active filters; compact rows (status, title, urgency, service, source, number, the last note, age, who's assigned) with checkboxes; a bulk bar with select-all, **Acknowledge**, **Resolve** and **More ▾** (snooze, reassign, escalate, merge); paging (50 a page). **+ New incident** at the top | 1 (assigned to me, reassign, snooze and merge in 2) |
| `/incidents/{n}` | Header with badges and actions (**Snooze ▾** is a menu of lengths for an acknowledged incident); alerts table; timeline with an add-note box, where the writer of a note can **Edit** it (V47) and skipped or failed notifications stand out (V48); details (urgency can be changed there), "who's been told" and source-data panels | 1 (who's been told in 2) |
| `/incidents/new` | **New incident** (V49): service, what's wrong and how urgent (three cards, starting at the service's default). **Advanced** holds the API's options and the same call as curl, Python, a Home Assistant action and JavaScript, updated as you type; using any of them sends it as an API event. `/services/{id}/trigger` redirects here | 2 |
| `/incidents/{n}/{action}` | A small sheet with a note box for acknowledge, resolve, un-acknowledge, reassign (a person or a policy), escalate, snooze (1, 4, 8 or 24 hours, or custom) and merge (pick the other open incidents) | 1 (the last four in 2) |
| `/incidents/act/{action}?n=…` | The same sheet for several incidents, from the list's bulk buttons | 2 |
| `/services` | Rows: name and description, state (triggered, acknowledged or all clear), policy, last incident, integrations. With no services, what a service is for and examples | 1 |
| `/services/new`, `/services/{id}/settings` | Name, description, policy, default urgency, grouping window, trigger delay, ack timeout, auto-resolve, beside an explanation of what a service is for | 1 |
| `/services/{id}` | Header buttons **New incident**, **Start maintenance ▾** (1, 2, 4 or 24 hours, or plan a window) and **+ Add integration**. A banner shows a current maintenance window and links to it. Tabs: **Open** (its open incidents), **All incidents** (`/services/{id}/incidents`, the same rows, on the service's own page), **Integrations** (each row has **Setup guide** and, for admins, **Delete**, plus copy-paste examples), **Settings**. The sidebar is read-only: who's told, a settings summary with **Edit settings**, and the fixed severity mapping (V44) | 1 |
| `/services/{id}/integrations/new` | A card per kind (Grafana, Lockdown API, Events v2), each with an **Add** button; the key is shown once, with its setup steps. If the service already has one of that kind, its card points to that integration's setup guide, with **Make a separate key anyway** (V52). The Home Assistant card links to the connection instead, because HA's integration is added by itself | 1 (Home Assistant in 3) |
| `/integrations/{id}` | Setup guide: service, type, key hint, last alert and the steps, with the key left as a placeholder; admins get **New key** and **Delete** | 1 |
| `/escalation-policies`, `/escalation-policies/{id}`, `…/new`, `…/{id}/edit` | List; a policy's layers, the services using it and warnings; the layers editor (targets, delay, add and remove layers, repeat). Admin only for changes | 2 |
| `/people`, `/people/{id}` | List; a person's rules for each urgency (**Edit** and **+ Add rule** open the form in the row, V50), contact methods, "right now" presence, the escalation policies they're on (admins can **Edit** a policy, take them off, or add them to a layer, V51); tabs for Incidents, **Presence** (an HA entity and its "yes" states for home, awake and in a meeting, with the current state) and Notifications (their deliveries). A person edits their own rules and presence; admins can edit anyone's | 2 (Presence tab in 3) |
| `/people/{id}/rules/new`, `/people/{id}/rules/{rule}`, `/people/{id}/methods/new` | Rule form (urgency, delay, a contact method or "every phone"/"every desktop", style, repeat, conditions) and contact-method form: a phone, notify service or script picked from what HA found, or typed in; desktops come only from pairing | 2 (picking from HA in 3) |
| `/people/{id}/pair`, `/devices/link` | Pair a computer: how to start from the agent, and the person's computers with whether they're online and in use; the page the agent opens to confirm pairing (admins pick whose computer it is) | 4 |
| `/people/{id}/tokens` | API tokens for the scripts API: make one (only for yourself), shown once with curl examples; the list with when each was last used; Revoke. Admins can see and revoke anyone's | 5 |
| `/integrations` | A **Home Assistant** card (Connected, Not connected or Not set up; versions; what HA found; admins get **Connect Home Assistant** or **New connection token**, and **Disconnect**), then a pointer to the services, whose pages hold the alert keys, and the last nightly backup at the bottom (V52) | 1 (HA connection in 3, backups in 5) |
| `/integrations/home-assistant/connect` (POST) | The one-time connection token, with the HACS and HA setup steps | 3 |
| `/maintenance`, `/maintenance/new`, `/maintenance/{id}` | Current and planned windows as rows: what they cover (some services or **Everything**), when they start or end and how long they last (exact times on hover), how many alerts they held back, **Edit** and **End now** (or **Cancel**). Plan a window: services or Everything, start now or at a time, and a length. A window's page edits it (a started one keeps its start) and lists what it held back (V46) | 2 |
| `/sign-in`, `/auth/callback`, `/sign-out` | OIDC (D46) | 1 |

## Live updates
`GET /events` is an SSE stream of `changed` events carrying the incident number. Pages re-fetch the parts they show (`/incidents?partial=table`, `/incidents/{n}?partial=timeline`, and so on) with htmx. A badge in the nav counts the triggered incidents everywhere, and the tab title shows "(3) Incidents · Lockdown".
