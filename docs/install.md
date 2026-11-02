# Installing the hub

Phase 1 covers the hub only. Desktop agents and the Stream Deck plugin come later (`roadmap.md`).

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
| `MQTT_URL` | `mqtt://mosquitto:1883` | Mosquitto on the internal network. Credentials can go in the URL or in `MQTT_USERNAME` / `MQTT_PASSWORD`; leave them out for an anonymous broker |
| `LOCKDOWN_LISTEN`, `LOCKDOWN_DATA` | `0.0.0.0:8080`, `/data` | Defaults; rarely changed |
| `RUST_LOG` | `lockdown_hub=debug` | Log detail |

The hub starts without Grafana, HA or MQTT configured and logs what's missing, which helps when setting up one piece at a time.

Publish the port only on the Docker host's LAN address and its tailnet address, never on a public interface. Mosquitto stays on the internal network (D9).

The API token for Phase 1 (until the hub page has sign-in):

```bash
docker exec lockdown-hub lockdown-hub token
```

## 3. Grafana (13.0.2)

1. **Administration > Users and access > Service accounts > Add service account**, role **Admin** (or Editor with the alerting provisioning permissions), then **Add service account token**. Put the token in `GRAFANA_TOKEN`.
2. Start the hub. Within 30 seconds it:
   - creates a webhook contact point per chain, named `Lockdown: <chain>` (for example `Lockdown: Everyone`). They're provisioned, so Grafana shows them as read-only: change chains in the hub.
   - adds one notification policy at the top of the tree, matching `severity=~"info|notice|warning|critical|emergency"`, with a child policy per ready-made route (`routing.md`). This happens once; after that the routes are yours to edit in Grafana's policy editor, and the hub reads them back every minute. Alerts without a Lockdown `severity` label keep going wherever they went before.
3. Give a rule a `severity` label (and a `route` label if it isn't `household`). For urgent rules, use a 10 s evaluation interval and no pending period.

The hub reconciles with Grafana's active alerts on startup and every 30 s, so a missed webhook never loses an alarm.

## 4. VictoriaMetrics: scrape the hub

Add the hub to VictoriaMetrics' scrape config (`-promscrape.config`, or vmagent's), so Grafana can read presence and the heartbeat (D40):

```yaml
scrape_configs:
  - job_name: lockdown
    scrape_interval: 15s
    static_configs:
      - targets: ["lockdown-hub:8080"]
```

Metrics: `lockdown_hub_up`, `lockdown_presence_home`, `lockdown_presence_awake`, `lockdown_presence_in_meeting`, `lockdown_presence_mic_active`, `lockdown_presence_free`, `lockdown_presence_at_computer` (all with a `person` label), and `lockdown_alarms_active{level,state}`.

### Hub heartbeat rule (user story 12)

A Grafana rule on the VictoriaMetrics data source, sent to the **existing email contact point**, not to a Lockdown chain (a broken hub can't deliver its own alarm):

- Query: `sum(count_over_time(lockdown_hub_up[2m])) or vector(0)`, alert when it's **below 1**. (It always returns a value, so Grafana never sees "no data" while the hub is healthy.)
- No `severity` label, so it skips the Lockdown policy and follows your existing email routing.

## 5. Home Assistant

- **People** are imported from HA's `person.*` entities the first time the hub connects. Each gets the notify service `mobile_app_<device>` and the awake sensor `binary_sensor.<device>_focus` from the person's first device tracker, and HA administrators become hub admins. Check them with `GET /api/people` and change them with `PUT /api/people/<id>` (the hub page takes this over in Phase 2).
- **MQTT discovery** adds `sensor.lockdown_level`, `sensor.lockdown_active_count`, `binary_sensor.lockdown_hub` and `switch.lockdown_drill_mode` under a "Lockdown" device.
- **Lights**: [`homeassistant/lights-by-level.yaml`](../homeassistant/lights-by-level.yaml) is an example automation (Level 3 flashes amber, Level 4 solid red, restored when clear). Paste it into the automation editor's YAML view and change the lights.
- **Hub offline**: [`homeassistant/hub-offline.yaml`](../homeassistant/hub-offline.yaml) pushes straight to the admin's iPhone when the hub's last-will fires.

### Work calendar (D42)

1. Add HA's **Google Calendar** integration and choose the work calendar. It creates an entity like `calendar.work`, which is `on` during an event.
2. Set that entity as the person's calendar:

   ```bash
   curl -X PUT http://lockdown-hub:8080/api/people/dylan \
     -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
     -d '{"name":"Dylan","ha_person_entity":"person.dylan","ha_notify_service":"mobile_app_dylans_iphone","ha_awake_entity":"binary_sensor.dylans_iphone_focus","ha_calendar_entity":"calendar.work","roles":["admin","member"]}'
   ```

   All-day events also turn a calendar entity `on`. If the calendar has those, point `ha_calendar_entity` at a template binary sensor that ignores them instead.

### Missed-meeting rule (user story 2)

On the VictoriaMetrics data source, labels `severity=warning`, `route=personal`, `person=dylan`:

```
lockdown_presence_in_meeting{person="dylan"} == 1
  and on(person) lockdown_presence_mic_active{person="dylan"} == 0
```

with a 2-minute pending period. `lockdown_presence_mic_active` comes from the desktop agent, so this rule starts working in Phase 3.

## 6. Try it

On a computer that can reach the hub:

```bash
TOKEN=$(docker exec lockdown-hub lockdown-hub token)
```

```bash
curl -X POST http://lockdown-hub:8080/api/drill -H "Authorization: Bearer $TOKEN" \
  -H 'Content-Type: application/json' -d '{"level":"warning"}'
```

Every phone gets a push marked DRILL. Open the hub page to see it, and acknowledge from the iPhone.
