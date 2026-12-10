-- Lockdown v2 schema (docs/v2/model.md). Times are Unix milliseconds.

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE people (
    id           INTEGER PRIMARY KEY,
    name         TEXT NOT NULL,
    oidc_subject TEXT UNIQUE,
    email        TEXT,
    is_admin     INTEGER NOT NULL DEFAULT 0,
    created_at   INTEGER NOT NULL
);

CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    person_id  INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);

CREATE TABLE services (
    id                 INTEGER PRIMARY KEY,
    name               TEXT NOT NULL UNIQUE COLLATE NOCASE,
    description        TEXT NOT NULL DEFAULT '',
    default_urgency    TEXT NOT NULL DEFAULT 'high' CHECK (default_urgency IN ('high', 'low')),
    group_window_min   INTEGER NOT NULL DEFAULT 0,
    created_at         INTEGER NOT NULL
);

CREATE TABLE integrations (
    id            INTEGER PRIMARY KEY,
    service_id    INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    name          TEXT NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('api', 'events_v2', 'grafana', 'home_assistant')),
    key_hash      TEXT NOT NULL UNIQUE,
    key_hint      TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    last_event_at INTEGER
);

CREATE TABLE incidents (
    number          INTEGER PRIMARY KEY,
    service_id      INTEGER NOT NULL REFERENCES services(id),
    title           TEXT NOT NULL,
    status          TEXT NOT NULL CHECK (status IN ('triggered', 'acknowledged', 'resolved')),
    urgency         TEXT NOT NULL CHECK (urgency IN ('high', 'low')),
    priority        INTEGER CHECK (priority BETWEEN 1 AND 5),
    is_drill        INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL,
    acknowledged_at INTEGER,
    acknowledged_by INTEGER REFERENCES people(id),
    resolved_at     INTEGER,
    last_note       TEXT
);
CREATE INDEX incidents_open ON incidents (status, created_at);
CREATE INDEX incidents_service ON incidents (service_id, created_at);

CREATE TABLE alerts (
    id             INTEGER PRIMARY KEY,
    incident       INTEGER NOT NULL REFERENCES incidents(number),
    service_id     INTEGER NOT NULL REFERENCES services(id),
    integration_id INTEGER REFERENCES integrations(id) ON DELETE SET NULL,
    dedup_key      TEXT NOT NULL,
    title          TEXT NOT NULL,
    source         TEXT NOT NULL,
    severity       TEXT,
    details_json   TEXT NOT NULL DEFAULT 'null',
    links_json     TEXT NOT NULL DEFAULT '[]',
    status         TEXT NOT NULL CHECK (status IN ('triggered', 'resolved')),
    event_count    INTEGER NOT NULL DEFAULT 1,
    created_at     INTEGER NOT NULL,
    last_event_at  INTEGER NOT NULL,
    resolved_at    INTEGER
);
-- At most one triggered alert per service and dedup key.
CREATE UNIQUE INDEX alerts_open_dedup ON alerts (service_id, dedup_key) WHERE status = 'triggered';
CREATE INDEX alerts_incident ON alerts (incident);

CREATE TABLE log_entries (
    id        INTEGER PRIMARY KEY,
    incident  INTEGER NOT NULL REFERENCES incidents(number),
    at        INTEGER NOT NULL,
    kind      TEXT NOT NULL,
    person_id INTEGER REFERENCES people(id),
    text      TEXT NOT NULL,
    detail    TEXT
);
CREATE INDEX log_entries_incident ON log_entries (incident, at);

CREATE TABLE audit_log (
    id          INTEGER PRIMARY KEY,
    at          INTEGER NOT NULL,
    person_id   INTEGER REFERENCES people(id),
    entity      TEXT NOT NULL,
    entity_id   TEXT,
    change_json TEXT NOT NULL
);
