# Installing the hub

The hub first (sections 1–7), then backups (8), the desktop agents (9) and the Stream Deck plugin (10).

## 1. Image

Woodpecker CI builds `crates/hub/Dockerfile` and pushes it to the zot registry as `<registry>/lockdown/hub` (D39), tagged `latest` and `sha-<commit>`, plus the version on git tags. The pipeline is `.woodpecker/hub.yaml`:

- `check`: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, with the Rust cache from `s3-cache` (`preset: rust`).
- `publish`: `zot-publish`, with kaniko's layer cache kept in S3 (`preset: kaniko`). Runs on pushes to `main`, tags and manual runs, and only when `crates/`, `Cargo.*` or the pipeline changed. A manual run forces a rebuild.
- `build-check`: on pull requests, builds the image without pushing.

It uses the same secrets as Dylan's other repos: `registry`, `image_author`, `zot_ci_username`, `zot_ci_password`, `cache_s3_endpoint`, `cache_s3_access_key` and `cache_s3_secret_key`. Make them org-level secrets, or add them to the Lockdown repo.

To build locally from the repo root:

```bash
docker build -f crates/hub/Dockerfile -t lockdown-hub .
```

## 2. Compose

Copy the service from [`compose.sample.yml`](../compose.sample.yml) into the compose file that already runs Grafana, Home Assistant and Mosquitto, and set the network, container names and addresses to yours (D38). Only connection details and secrets go there:

| Variable | Example | What it is |
|---|---|---|
| `TZ` | `America/Los_Angeles` | Time zone for the 12-hour times in pushes and on the page |
| `LOCKDOWN_HUB_URL` | `http://lockdown-hub:8080` | How Grafana reaches the hub; the webhook contact points point here |
| `LOCKDOWN_PUBLIC_URL` | `http://lockdown.example.ts.net:8080` | How phones and browsers reach the hub page; links in pushes use it |
| `GRAFANA_URL`, `GRAFANA_TOKEN` | `http://grafana:3000` | Grafana and a service-account token (step 3) |
| `HA_URL`, `HA_TOKEN` | `http://homeassistant:8123` | Home Assistant and a long-lived access token from an **admin** user |
| `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET` | `https://id.example.com` | Your OIDC provider and the client you create for Lockdown (step 3) |
| `LOCKDOWN_ADMIN_GROUP` | `lockdown-admin` (default) | Members of this group can change settings |
| `OIDC_GROUPS_CLAIM` | `groups` (default) | The claim that lists a person's groups |
| `MQTT_URL` | `mqtt://mosquitto:1883` | Mosquitto on the internal network. Credentials can go in the URL or in `MQTT_USERNAME` / `MQTT_PASSWORD`; leave them out for an anonymous broker |
| `LOCKDOWN_LISTEN`, `LOCKDOWN_DATA` | `0.0.0.0:8080`, `/data` | Defaults; rarely changed |
| `RUST_LOG` | `lockdown_hub=debug` | Log detail |

The hub starts without Grafana, HA, MQTT or OIDC configured and logs what's missing, which helps when setting up one piece at a time.

Publish the port only on the Docker host's LAN address and its tailnet address, never on a public interface. Mosquitto stays on the internal network (D9).

## 3. Sign-in (OIDC)

Everything is set up on the hub page, and the page signs people in with your OIDC provider (D46).

1. In the provider, add a client for Lockdown: a confidential client (client secret), authorization code flow, redirect URI **`<LOCKDOWN_PUBLIC_URL>/auth/callback`** (for example `http://lockdown.example.ts.net:8080/auth/callback`; the Settings page shows the exact one). Scopes `openid profile email groups`.
2. Make sure the ID token or userinfo includes the person's groups in a `groups` claim (or set `OIDC_GROUPS_CLAIM`), and create a `lockdown-admin` group with yourself in it.
3. Set `OIDC_ISSUER` (the URL the discovery document hangs off, without `/.well-known/…`), `OIDC_CLIENT_ID` and `OIDC_CLIENT_SECRET`, and restart the hub.

Anyone the provider signs in can use the hub. The first time someone signs in, the hub links them to a person: automatically if their username, name or email matches one person, otherwise it asks who they are. Members of `lockdown-admin` can change escalation policies, people and settings; everyone can act on alarms and set their own notification rules. The provider must be reachable over **HTTPS**: the hub trusts the ID token because it comes straight from the token endpoint over TLS (OIDC Core 3.1.3.7).

## 4. Grafana (13.0.2)

1. **Administration > Users and access > Service accounts > Add service account**, role **Admin** (or Editor with the alerting provisioning permissions), then **Add service account token**. Put the token in `GRAFANA_TOKEN`.
2. Start the hub. Within 30 seconds it:
   - creates one webhook contact point, **Lockdown**.
   - adds one notification policy at the top of the tree, **Lockdown**, matching the Lockdown `severity` values (`e`, `p-high`, `p-medium`, `p-low`, and the older names such as `p1` and `critical`) and sending to that contact point. A policy written before the levels were renamed (D63) has its matcher brought up to date once; nothing else about it is touched. This happens once (an older hub's route subtree is replaced, keeping its mute timings, and the old chains' contact points are removed). Add quiet hours to it as mute timings in Grafana's policy editor. Alerts without a Lockdown `severity` label keep going wherever they went before.
3. Give a rule a `severity` label (`e`, `p-high`, `p-medium` or `p-low`) and a `policy` label if it isn't `household` (see the hub page's **Escalation**; `routing.md`). Each person sets how they're told on **My rules**. For urgent rules, use a 10 s evaluation interval and no pending period.

The hub reconciles with Grafana's active alerts on startup and every 30 s, so a missed webhook never loses an alarm.

## 5. VictoriaMetrics: scrape the hub

Add the hub to VictoriaMetrics' scrape config (`-promscrape.config`, or vmagent's), so Grafana can see the hub's heartbeat and alarm counts (D40):

```yaml
scrape_configs:
  - job_name: lockdown
    scrape_interval: 15s
    static_configs:
      - targets: ["lockdown-hub:8080"]
```

Metrics: `lockdown_hub_up` and `lockdown_alarms_active{level,state}`. Presence isn't here: it lives in Home Assistant, and what the desktop agents report (Phase 3) is published to HA over MQTT, so it reaches VictoriaMetrics the same way as the rest of your HA data (D48).

### Hub heartbeat rule (user story 12)

A Grafana rule on the VictoriaMetrics data source, sent to the **existing email contact point**, not to the Lockdown contact point (a broken hub can't deliver its own alarm):

- Query: `sum(count_over_time(lockdown_hub_up[2m])) or vector(0)`, alert when it's **below 1**. (It always returns a value, so Grafana never sees "no data" while the hub is healthy.)
- No `severity` label, so it skips the Lockdown policy and follows your existing email routing.

To make it: **Alerting › Alert rules › New alert rule**, pick the VictoriaMetrics data source, paste the query, set the threshold to *Is below 1*, evaluate every 1 minute with a 1 minute pending period, and under *Notifications* pick your email contact point.

### Dashboard (optional)

[`grafana/lockdown-hub-dashboard.json`](../grafana/lockdown-hub-dashboard.json) shows whether the hub is up, how many alarms need attention, are acknowledged or are E, and active alarms over time by level and by state. In Grafana: **Dashboards › New › Import**, upload the file (or paste it), and pick the VictoriaMetrics data source when asked. History, timelines and who acked stay on the hub page.

## 6. Home Assistant

- **People** are imported from HA's `person.*` entities the first time the hub connects, with the notify service `mobile_app_<device>` and the awake sensor `binary_sensor.<device>_focus` guessed from the person's first device tracker. Check and change them on the **People** page.
- **Presence** can come from **any** HA entity (D45). On each person's page, pick an entity for *Home*, *Awake* and *In a meeting*, and the states that count as "yes" (`home`, `on`, `off`…). The page shows what the entity says right now and what that means, so you can see whether it works. Use "Send a test push" to check the phone.
  - *Home*: `person.dylan` (`home`) works out of the box.
  - *Awake*: the iPhone Focus sensor is `off` when no Focus is on, but any Focus (Work too) turns it on. An `input_boolean` or a sleep sensor you trust is better.
  - *In a meeting*: see below.
- **MQTT discovery** adds `sensor.lockdown_level`, `sensor.lockdown_active_count`, `binary_sensor.lockdown_hub` and `switch.lockdown_drill_mode` under a "Lockdown" device.
- **Blueprints** (P47): import each one in **Settings › Automations & scenes › Blueprints › Import blueprint** with its GitHub link, then **Create automation** from it and fill in the form. (Or copy the files to `config/blueprints/automation/lockdown/` and reload.)
  - [**Lockdown alarm from a state**](../homeassistant/blueprints/automation/lockdown/alarm-from-state.yaml) and [**from a number**](../homeassistant/blueprints/automation/lockdown/alarm-from-number.yaml) (D62): raise an alarm straight from Home Assistant, with no Grafana rule. Pick what to watch (a leak sensor that's `on`, soil moisture below 20), how long it has to stay that way, the alarm's name, its level and its escalation policy. The alarm ends by itself when the thing is back to normal. The hub page's **Guide › Home Assistant** walks through it. They need Home Assistant's MQTT integration on the same broker as the hub.
  - [**Lockdown lights by level**](../homeassistant/blueprints/automation/lockdown/lights-by-level.yaml): pick the lights, the lowest level that changes them (P-high by default), a colour and whether to flash for P-medium, P-high and E (amber flashing for P-high, solid red for E by default), the brightness, and whether drills light them up. The lights go back to how they were when the level drops below it. That uses a scene saved at the start, which Home Assistant forgets when it restarts, so lights changed before an HA restart aren't restored afterwards.
  - [**Lockdown hub offline**](../homeassistant/blueprints/automation/lockdown/hub-offline.yaml): pick the phones (their Companion app devices) and how long the hub must be offline first (1 minute by default). It pushes "Lockdown hub offline" straight from HA, since a stopped hub can't, and "back online" when it returns.

### Work calendar (D42)

1. Add HA's **Google Calendar** integration and choose the work calendar. It creates an entity like `calendar.work`, which is `on` during an event.
2. On your People page, set *In a meeting* to `calendar.work`, counting `on` as yes.

All-day events also turn a calendar entity `on`. If the calendar has those, build a template binary sensor in HA that ignores them, and pick that instead.

## 7. Try it

1. Open the hub page and sign in.
2. **Settings › Test alarm**: choose a level and escalation policy and press **Start drill**. Every phone it reaches gets a push marked DRILL.
3. Acknowledge it from the iPhone or the page, then press **All clear**.

If a push didn't arrive, the drill's page says who **couldn't be told** and why, in Home Assistant's own words (for example a notify service that doesn't exist). A red line at the top of every page means Home Assistant isn't connected at all.

## 8. Backups

Every night after 3 AM (in `TZ`), the hub writes a copy of its database to `/data/backups/lockdown-YYYY-MM-DD.db` and keeps the newest 14. It also removes what's past keeping: resolved alarms and audit entries older than 2 years, presence history older than 90 days and expired sign-ins (P42). **Settings** shows the last backup, or what went wrong.

The copies are inside the `/data` volume, so copy that folder somewhere else as well (your usual backup of the Docker host covers it).

To restore one: stop the hub, replace `lockdown.db` in the volume with the copy (and delete `lockdown.db-wal` and `lockdown.db-shm` beside it), then start the hub. It reconciles with Grafana's active alerts within 30 seconds, so alarms that started or ended since the copy are picked up.

## 9. Desktop agents

On each computer, build the agent and start it ([`desktop-agent.md`](desktop-agent.md) § Building and running). Its Settings window opens by itself the first time: enter the hub's address (the LAN or Tailscale name, as in `LOCKDOWN_PUBLIC_URL`), press **Sign in**, sign in to the hub page in the browser that opens and press **Link this computer**. Tick **Start Lockdown when I sign in to this computer**. The computer then shows up in **Settings › Desktop computers** on the hub page, and its `binary_sensor.lockdown_<id>_online`, `binary_sensor.lockdown_<id>_in_use` and `sensor.lockdown_<id>_alarms_showing` appear in Home Assistant.

## 10. Stream Deck plugin

On a computer with a Stream Deck (app 7.1 or later) and the agent running: download `com.lockdown.streamdeck.streamDeckPlugin` from S3 (the `public` bucket, `lockdown/streamdeck/branch/main/`, published by CI with the `artifact-publish` plugin), double-click it and drag the **Lockdown** keys onto the deck. Step by step, building it yourself, and troubleshooting: [`streamdeck.md`](streamdeck.md).

CI's publish step uses the same S3 secrets as the Rust cache (`cache_s3_endpoint`, `cache_s3_access_key`, `cache_s3_secret_key`), so those credentials need write access to the `public` bucket.
