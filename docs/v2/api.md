# Trigger API (v2)

There are two ways to send alerts, and both reach the same code (V4):

- **The Lockdown API**: short and friendly. Only a title is required.
- **The Events v2-compatible endpoint**: the same request shape as PagerDuty's Events API v2, so anything that can send to PagerDuty can send to Lockdown. Grafana's built-in PagerDuty contact point is one of them.

Every integration key works on both endpoints. The key decides the service.

## Lockdown API

`POST /api/v2/alerts`, with the key in a header:

```bash
curl http://lockdown.lan:8080/api/v2/alerts \
  -H "Authorization: Bearer ld_q71xk2…" \
  -d '{"title": "Washer finished but door not opened", "dedup": "washer-door"}'
```

or in the path, for tools that can only call a URL (V16):

```bash
curl http://lockdown.lan:8080/api/v2/alerts/ld_q71xk2… -d "Washer finished"
```

### Body

JSON (any or no `Content-Type` is fine, as long as it parses), or **plain text**, which is the title of a trigger.

| Field | Type | Default | Meaning |
|---|---|---|---|
| `title` | string, up to 1024 chars | required for `trigger` | What's wrong. `summary` and `message` are accepted too |
| `action` | `trigger` `acknowledge` `resolve` | `trigger` | `ack` and `resolved` work too |
| `dedup` | string, up to 255 chars | made up | Same key, same alert. Required for `acknowledge` and `resolve`. `dedup_key` and `key` are accepted too |
| `urgency` | `high` `low` | from severity, or the service default | |
| `priority` | `P1` to `P5` (any case, or just `1` to `5`) | from severity, or none | |
| `severity` | `critical` `error` `warning` `info` | none | Mapped by the service (`model.md`) |
| `details` | any JSON | none | Shown on the incident page as key and value pairs |
| `links` | list of URLs, or `{"href", "text"}` objects | none | Shown on the incident page. Only `http://` and `https://` links are kept |
| `source` | string | the integration's name | Where it came from, e.g. a host name |

Unknown fields are ignored.

### Responses

`201 Created` when a new alert was made, and `200 OK` otherwise:

```json
{
  "ok": true,
  "action": "trigger",
  "result": "created",
  "dedup": "washer-door",
  "alert": 4411,
  "incident": 1043,
  "incident_url": "http://lockdown.lan:8080/incidents/1043",
  "urgency": "low",
  "priority": null
}
```

`result` is one of:

- `created`: a new alert opened a new incident.
- `grouped`: a new alert joined an open incident.
- `updated`: the same dedup key as a triggered alert.
- `acknowledged`, `resolved`.
- `ignored`: nothing to acknowledge or resolve, or the incident was already in that state.
- `suppressed`: during a maintenance window (phase 2).

Errors are always JSON, with a sentence a person can act on:

| Status | When | Example `error` |
|---|---|---|
| 400 | Bad body | `title is required to trigger an alert` · `urgency must be "high" or "low", not "urgent"` · `dedup is required to resolve an alert` |
| 401 | No key | `send the integration key as "Authorization: Bearer <key>" or at the end of the URL` |
| 403 | Wrong key | `that integration key isn't valid (it may have been deleted or rotated)` |
| 413 | Body over 64 KiB | |

```json
{ "ok": false, "error": "title is required to trigger an alert", "docs": "http://lockdown.lan:8080/services/3/integrations" }
```

## Events v2-compatible endpoint

`POST /v2/enqueue` takes PagerDuty Events API v2 bodies:

```json
{
  "routing_key": "ld_8kq2…",
  "event_action": "trigger",
  "dedup_key": "grafana:freezer-temp",
  "payload": {
    "summary": "Freezer temperature is 2.1 °F",
    "source": "grafana",
    "severity": "critical",
    "custom_details": { "value": "2.1 °F" }
  },
  "links": [{ "href": "http://grafana.lan/d/…", "text": "Panel" }],
  "client": "Grafana",
  "client_url": "http://grafana.lan/alerting/…"
}
```

| Events v2 field | Lockdown field |
|---|---|
| `routing_key` | the integration key |
| `event_action` | `action` |
| `dedup_key` | `dedup` |
| `payload.summary` | `title` |
| `payload.severity` | `severity` |
| `payload.source`, `component`, `group`, `class` | `source`, and the rest go into `details` |
| `payload.custom_details` | `details` |
| `links`, `client_url` | `links` |

The response matches PagerDuty's: `202 {"status": "success", "message": "Event processed", "dedup_key": "…"}`, or `400 {"status": "invalid event", "message": "Event object is invalid", "errors": ["…"]}`. Lockdown's own fields (`incident`, `incident_url`) are added to the success response. `images` and `payload.timestamp` are accepted and ignored.

### Grafana

In Grafana, under **Alerting › Contact points**, add a **PagerDuty** contact point:

- **Integration Key**: the key of the service's Grafana integration.
- **Optional settings › API URL**: `http://lockdown-hub:8080/v2/enqueue` (the hub's address on the Docker network).
- **Severity**: `{{ .CommonLabels.severity }}`, or a fixed value.

Grafana sends `resolve` with the same dedup key when the alert clears, so the incident resolves by itself. Each service page shows these steps with the key filled in.

## Home Assistant

The HA integration's `lockdown.trigger`, `lockdown.acknowledge` and `lockdown.resolve` actions take the same fields, plus `service` (`homeassistant.md`). They don't need a key: the integration's own long-lived token is enough. The integration's endpoints, `POST /api/v2/ha/connect` and `GET /api/v2/ha/ws`, are described in `homeassistant.md`.

## Scripts API (phase 5)

Reading and acting on incidents from scripts (`GET /api/v2/incidents`, `POST /api/v2/incidents/{n}/acknowledge` and so on), with personal tokens made on the person's page. Like v1's D60, it never changes setup.
