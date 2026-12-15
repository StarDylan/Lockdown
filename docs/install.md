# Installing Lockdown

The hub first (sections 1 to 4), then Grafana and other sources (5), Home Assistant (6), the computers (7), monitoring (8) and backups (9). Section 10 tries it end to end.

## 1. Image

Woodpecker CI builds `crates/hub/Dockerfile` and pushes it to the zot registry as `<registry>/lockdown/hub`, tagged `latest` and `sha-<commit>`, plus the version on git tags. The pipeline is `.woodpecker/hub.yaml`:

- `check`: `cargo fmt --all --check`, `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --locked`, with the Rust cache from `s3-cache`.
- `publish`: `zot-publish`, with kaniko's layer cache kept in S3. Runs on pushes to `main`, tags and manual runs, when `crates/`, `Cargo.*` or the pipeline changed. A manual run forces a rebuild.
- `build-check`: on pull requests, builds the image without pushing.

It uses the same secrets as Dylan's other repos: `registry`, `image_author`, `zot_ci_username`, `zot_ci_password`, `cache_s3_endpoint`, `cache_s3_access_key` and `cache_s3_secret_key`.

To build it locally from the repository root:

```bash
docker build -f crates/hub/Dockerfile -t lockdown-hub .
```

## 2. Compose

Copy the service from [`compose.sample.yml`](../compose.sample.yml) into your compose file and set the network, names and addresses to yours. Only connection details and secrets go there (D44); everything else is set up on the hub's pages.

| Variable | Example | What it is |
|---|---|---|
| `TZ` | `America/Los_Angeles` | Time zone for the 12-hour times on the pages and in pushes, and for the 3 AM backup |
| `LOCKDOWN_PUBLIC_URL` | `http://lockdown.example.ts.net:8080` | How browsers, phones, agents and sources reach the hub. Links in pushes and API answers use it |
| `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_CLIENT_SECRET` | `https://id.example.com` | Your OIDC provider and the client you make for Lockdown (section 3) |
| `LOCKDOWN_ADMIN_GROUP` | `lockdown-admin` (default) | Members of this group are admins |
| `OIDC_GROUPS_CLAIM` | `groups` (default) | The claim that lists a person's groups |
| `LOCKDOWN_HEARTBEAT_URL` | `https://cronitor.link/p/<key>/lockdown` | Optional. Where the hourly health check reports (section 8) |
| `LOCKDOWN_LISTEN`, `LOCKDOWN_DATA` | `0.0.0.0:8080`, `/data` | Defaults; rarely changed |
| `RUST_LOG` | `lockdown_hub=debug` | Log detail |

Keep `/data` on a volume: it holds the database (`lockdown.db`) and the nightly backups. Publish the port only on the Docker host's LAN address and its tailnet address, never on a public interface (D9, D10). The image has a health check (`lockdown-hub healthcheck`, which calls `/healthz`).

## 3. Sign-in (OIDC)

The hub signs people in with your OIDC provider (D46).

1. In the provider, add a confidential client for Lockdown (authorization code flow) with the redirect URI **`<LOCKDOWN_PUBLIC_URL>/auth/callback`**, for example `http://lockdown.example.ts.net:8080/auth/callback`, and the scopes `openid profile email groups`.
2. Make sure the ID token or userinfo lists the person's groups in a `groups` claim (or set `OIDC_GROUPS_CLAIM`), and make a `lockdown-admin` group with yourself in it.
3. Set `OIDC_ISSUER` (the URL the discovery document hangs off, without `/.well-known/…`), `OIDC_CLIENT_ID` and `OIDC_CLIENT_SECRET`, and restart the hub.

Anyone the provider signs in can use the hub. The first sign-in makes the person (V23). Admins change services, integrations, escalation policies and anyone's notifications; everyone can act on incidents and set up their own notifications. The provider must be reachable over **HTTPS**.

## 4. Services and escalation

Sign in, then:

1. **Escalation Policies › + New Escalation Policy**: for example *Household*, with one layer that targets **Everyone** (`notifications.md`). A service without a policy assigns nobody.
2. **Services › New service**: one per thing that can go wrong, e.g. *Appliances* or *Network*, with its default urgency and escalation policy (`model.md`).
3. **People › (your name)**: your default notification rules already send to every phone and every desktop. Add contact methods as you connect Home Assistant (section 6) and pair computers (section 7).

## 5. Grafana and other sources

Each source sends to an **integration** on a service; its key decides the service. On the service's **Integrations** tab, choose **+ Add integration** and pick the kind. The key is shown once, with setup steps for that kind.

- **Grafana**: a PagerDuty contact point with the integration key, and the **API URL** under its optional settings set to `http://lockdown-hub:8080/v2/enqueue` (the hub on the Docker network) or `<LOCKDOWN_PUBLIC_URL>/v2/enqueue` (`api.md` § Grafana).
- **Scripts, Uptime Kuma, anything with a URL**: `POST /api/v2/alerts` with the key (`api.md`). **New incident › Advanced** shows the call as curl, Python, a Home Assistant action and JavaScript.

## 6. Home Assistant

Install the **Lockdown** integration from HACS (a custom repository, `https://github.com/StarDylan/Lockdown`), then connect it with a token from the hub's **Integrations › Home Assistant** card. `homeassistant.md` has the steps. Once it's connected:

- People pick their phones, notify services and scripts as contact methods.
- **People › (person) › Presence** picks the HA entities for home, awake and in a meeting.
- Automations call `lockdown.trigger`, and HA gets Lockdown entities for dashboards and lights.

## 7. Computers and the Stream Deck

Build the desktop agent on each Mac or Windows PC (`clients.md` § Building and running the agent), open it, enter the hub's address (`LOCKDOWN_PUBLIC_URL`) and press **Sign in**. The browser opens the hub: sign in and press **Pair this computer**. **People › (person) › Pair a computer** shows the same steps and lists the paired computers.

For a Stream Deck, install the plugin on the same computer (`clients.md` § Stream Deck plugin) and drag **Lockdown › Status** onto a key.

## 8. Monitoring with VictoriaMetrics

Add the hub to VictoriaMetrics' scrape config (`-promscrape.config`, or vmagent's):

```yaml
scrape_configs:
  - job_name: lockdown
    scrape_interval: 15s
    static_configs:
      - targets: ["lockdown-hub:8080"]
```

`/metrics` has:

| Metric | Says |
|---|---|
| `lockdown_hub_up` | 1 while the hub runs |
| `lockdown_incidents_open{status,urgency}` | Open incidents: `triggered` or `acknowledged`; `emergency`, `urgent` or `low` |
| `lockdown_agents_connected` | Desktop agents connected now |
| `lockdown_backup_last_success_timestamp_seconds` | When the last nightly backup was written (missing until the first one works) |

Two Grafana rules on the VictoriaMetrics data source are worth having. Send them to your **existing email contact point**, not to Lockdown, because a broken hub can't deliver its own alert:

- **Hub down**: `sum(count_over_time(lockdown_hub_up[2m])) or vector(0)`, alerting when it's **below 1**, evaluated every minute with a 1 minute pending period.
- **Backup stale**: `time() - lockdown_backup_last_success_timestamp_seconds`, alerting when it's **above 129600** (36 hours).

The Incidents page is the dashboard for incidents themselves (V17).

### Health check (V60, V61)

Every hour the hub checks itself and reports to `LOCKDOWN_HEARTBEAT_URL`. With Cronitor, make a **Heartbeat** monitor named `lockdown` that expects a ping every hour, and use its telemetry URL, `https://cronitor.link/p/<your key>/lockdown`. The hub adds `state=complete`, or `state=fail` and a `message` such as:

> Grafana watchdog on Homelab has sent nothing for 3 hours; it should send something every 2 hours. Couldn't notify Dylan by iPhone · critical push about #1041: Home Assistant said: Service not found (and 1 more).

The check fails when:

- a notification **failed** in the last hour (one skipped by a condition, or not sent because HA or a computer wasn't connected, doesn't count), or
- an integration set to **expect an event at least every N hours** has sent nothing for longer than that (set on the integration's page, off by default).

If the hub is down, nothing reaches the monitor, which alerts on the missed ping. The first report goes a minute after the hub starts. Other monitors that take a URL with a query, such as Healthchecks.io, work too. **Integrations › Health check** shows what's wrong now and how the last report went.

**Knowing when Grafana is down**: Grafana only sends when something fires, so the Grafana integration's page shows how to add a watchdog: a second Grafana integration marked **heartbeat only** and expected every 2 hours, and a Grafana rule that always fires (`vector(1)`) sent to it every hour. Heartbeats open no incidents; if they stop, the check fails.

## 9. Backups

Every night after 3 AM (in `TZ`), the hub writes a consistent copy of its database to `/data/backups/lockdown-YYYY-MM-DD.db` and keeps the newest 14. A new hub writes its first copy at once. The bottom of the **Integrations** page shows the last backup, or what went wrong; the hub's log has it too.

The copies are inside the `/data` volume, so copy that folder somewhere else as well (your usual backup of the Docker host covers it).

To restore, stop the hub, copy a backup over `/data/lockdown.db` (and remove `lockdown.db-wal` and `lockdown.db-shm` beside it), then start the hub.

## 10. Try it

1. On **Incidents**, press **+ New incident**, pick a service with an escalation policy, write a title that says it's a test, choose **Emergency**, and open it.
2. Your rules run: a paired computer shows the takeover and your phone gets a push. The incident's timeline says who was told, how, and whether it worked.
3. Acknowledge it from the computer, the phone or the page, then resolve it.

If a notification didn't arrive, the timeline says why: for example *not connected* when Home Assistant or the computer isn't connected, or HA's own error for a notify service that doesn't exist.
