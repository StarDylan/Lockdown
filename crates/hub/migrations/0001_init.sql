-- Lockdown hub schema, first version (docs/hub.md § SQLite schema).
-- Every timestamp is Unix milliseconds (UTC).

CREATE TABLE people (
    id                 TEXT PRIMARY KEY,          -- matches the `person` label, e.g. "dylan"
    name               TEXT NOT NULL,
    ha_person_entity   TEXT,                      -- person.dylan
    ha_notify_service  TEXT,                      -- mobile_app_dylans_iphone
    ha_awake_entity    TEXT,                      -- on = asleep, e.g. binary_sensor.dylans_iphone_focus
    ha_calendar_entity TEXT,                      -- on = in a meeting, e.g. calendar.work
    roles              TEXT NOT NULL DEFAULT 'member',  -- comma separated: admin, member
    password_hash      TEXT,
    created_at         INTEGER NOT NULL
);

CREATE TABLE devices (
    id              TEXT PRIMARY KEY,
    person_id       TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    kind            TEXT NOT NULL DEFAULT 'agent',
    name            TEXT NOT NULL,
    os              TEXT,
    token_hash      TEXT,
    paired_at       INTEGER,
    last_seen_at    INTEGER,
    version         TEXT,
    has_stream_deck INTEGER NOT NULL DEFAULT 0
);

-- Current presence. NULL means unknown.
CREATE TABLE presence (
    person_id   TEXT PRIMARY KEY REFERENCES people(id) ON DELETE CASCADE,
    home        INTEGER,
    at_computer INTEGER,
    awake       INTEGER,
    free        INTEGER,
    in_meeting  INTEGER,
    mic_active  INTEGER,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE presence_log (
    id        INTEGER PRIMARY KEY,
    person_id TEXT NOT NULL,
    field     TEXT NOT NULL,
    value     INTEGER,
    at        INTEGER NOT NULL
);
CREATE INDEX presence_log_person_at ON presence_log(person_id, at);

CREATE TABLE chains (
    id                        INTEGER PRIMARY KEY,
    slug                      TEXT NOT NULL UNIQUE,
    name                      TEXT NOT NULL,
    targets_json              TEXT NOT NULL,
    if_nobody                 TEXT NOT NULL,  -- wait | skip | everyone
    grafana_contact_point_uid TEXT,
    synced_at                 INTEGER,
    builtin                   INTEGER NOT NULL DEFAULT 0
);

-- Hub-side settings per route: things Grafana's policy tree can't hold.
CREATE TABLE route_settings (
    route               TEXT PRIMARY KEY,
    ack_timeout_minutes INTEGER,            -- acked but unresolved returns to Triggered
    raises_json         TEXT NOT NULL DEFAULT '{}'  -- {"3": 4}: step 3 raises to Level 4
);

CREATE TABLE alarms (
    id                 INTEGER PRIMARY KEY,
    label_key          TEXT NOT NULL,       -- hash of the alert's labels; identifies the series
    grafana_fingerprint TEXT,
    alertname          TEXT NOT NULL,
    title              TEXT NOT NULL,
    labels_json        TEXT NOT NULL,
    annotations_json   TEXT NOT NULL DEFAULT '{}',
    level              INTEGER NOT NULL,    -- current level, after any raise
    original_level     INTEGER NOT NULL,
    route              TEXT NOT NULL,
    kind               TEXT NOT NULL,       -- condition | event
    person             TEXT,
    backup             TEXT,
    depends            TEXT,
    state              TEXT NOT NULL,       -- triggered | acknowledged | resolved
    current_step       INTEGER NOT NULL DEFAULT 0,  -- 1-based; 0 = not started
    held               INTEGER NOT NULL DEFAULT 0,  -- quiet because its `depends` parent is active
    waiting            INTEGER NOT NULL DEFAULT 0,  -- chain is waiting for someone to match
    is_drill           INTEGER NOT NULL DEFAULT 0,
    source_firing      INTEGER NOT NULL DEFAULT 1,  -- Grafana still reports it firing
    repeat_interval_ms INTEGER,
    fired_at           INTEGER NOT NULL,
    first_acked_at     INTEGER,
    resolved_at        INTEGER,
    resolved_by        TEXT,                -- grafana | all_clear | event_ack
    silence_id         TEXT
);
CREATE INDEX alarms_label_key ON alarms(label_key);
CREATE INDEX alarms_state ON alarms(state);

CREATE TABLE alarm_acks (
    alarm_id  INTEGER NOT NULL REFERENCES alarms(id) ON DELETE CASCADE,
    person_id TEXT NOT NULL,
    acked_at  INTEGER NOT NULL,
    device_id TEXT,
    PRIMARY KEY (alarm_id, person_id)
);

CREATE TABLE alarm_events (
    id              INTEGER PRIMARY KEY,
    alarm_id        INTEGER NOT NULL REFERENCES alarms(id) ON DELETE CASCADE,
    at              INTEGER NOT NULL,
    actor_person_id TEXT,
    device_id       TEXT,
    action          TEXT NOT NULL,
    reason          TEXT,
    note            TEXT,
    data_json       TEXT
);
CREATE INDEX alarm_events_alarm ON alarm_events(alarm_id, at);

CREATE TABLE deliveries (
    id        INTEGER PRIMARY KEY,
    alarm_id  INTEGER NOT NULL REFERENCES alarms(id) ON DELETE CASCADE,
    person_id TEXT NOT NULL,
    device_id TEXT,                -- NULL for the phone
    channel   TEXT NOT NULL,       -- phone | desktop
    step      INTEGER NOT NULL,
    level     INTEGER NOT NULL,
    kind      TEXT NOT NULL,       -- push | desktop | repeat | all_clear
    sent_at   INTEGER NOT NULL,
    outcome   TEXT NOT NULL,       -- sent | failed
    error     TEXT
);
CREATE INDEX deliveries_alarm ON deliveries(alarm_id);

-- Persisted escalation schedule, so timers survive restarts (P6).
CREATE TABLE timers (
    id       INTEGER PRIMARY KEY,
    alarm_id INTEGER REFERENCES alarms(id) ON DELETE CASCADE,
    kind     TEXT NOT NULL,        -- step | repeat | snooze_end | ack_timeout | follow
    step     INTEGER NOT NULL DEFAULT 0,
    due_at   INTEGER NOT NULL,
    data_json TEXT
);
CREATE INDEX timers_due ON timers(due_at);

CREATE TABLE audit_log (
    id          INTEGER PRIMARY KEY,
    at          INTEGER NOT NULL,
    person_id   TEXT,
    entity      TEXT NOT NULL,
    entity_id   TEXT,
    change_json TEXT NOT NULL
);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
