-- Phase 2: escalation, notifications, timers and maintenance
-- (docs/v2/notifications.md). Times are Unix milliseconds.

CREATE TABLE escalation_policies (
    id           INTEGER PRIMARY KEY,
    name         TEXT NOT NULL UNIQUE COLLATE NOCASE,
    description  TEXT NOT NULL DEFAULT '',
    repeat_count INTEGER NOT NULL DEFAULT 0 CHECK (repeat_count BETWEEN 0 AND 9),
    created_at   INTEGER NOT NULL
);

-- Layers in order; `everyone` targets every person.
CREATE TABLE policy_layers (
    id        INTEGER PRIMARY KEY,
    policy_id INTEGER NOT NULL REFERENCES escalation_policies(id) ON DELETE CASCADE,
    position  INTEGER NOT NULL,
    delay_min INTEGER NOT NULL DEFAULT 10 CHECK (delay_min BETWEEN 1 AND 1440),
    everyone  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX policy_layers_policy ON policy_layers (policy_id, position);

CREATE TABLE layer_targets (
    layer_id  INTEGER NOT NULL REFERENCES policy_layers(id) ON DELETE CASCADE,
    person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    PRIMARY KEY (layer_id, person_id)
);

ALTER TABLE services ADD COLUMN policy_id INTEGER REFERENCES escalation_policies(id) ON DELETE SET NULL;
ALTER TABLE services ADD COLUMN trigger_delay_min INTEGER NOT NULL DEFAULT 0;
ALTER TABLE services ADD COLUMN ack_timeout_min INTEGER NOT NULL DEFAULT 0;
ALTER TABLE services ADD COLUMN auto_resolve_min INTEGER NOT NULL DEFAULT 0;
-- The severity mapping as JSON; empty means the defaults (model.md).
ALTER TABLE services ADD COLUMN severity_map TEXT NOT NULL DEFAULT '';

-- Where an incident's escalation has got to. `epoch` goes up whenever its
-- timers must start over (acknowledge, un-acknowledge, resolve, reassign,
-- snooze); `esc_step` goes up at each escalation. Jobs carry both and do
-- nothing if they no longer match.
ALTER TABLE incidents ADD COLUMN policy_id INTEGER REFERENCES escalation_policies(id) ON DELETE SET NULL;
ALTER TABLE incidents ADD COLUMN layer INTEGER NOT NULL DEFAULT 0;
ALTER TABLE incidents ADD COLUMN cycle INTEGER NOT NULL DEFAULT 0;
ALTER TABLE incidents ADD COLUMN started INTEGER NOT NULL DEFAULT 0;
ALTER TABLE incidents ADD COLUMN epoch INTEGER NOT NULL DEFAULT 0;
ALTER TABLE incidents ADD COLUMN esc_step INTEGER NOT NULL DEFAULT 0;
ALTER TABLE incidents ADD COLUMN next_escalation_at INTEGER;
ALTER TABLE incidents ADD COLUMN snoozed_until INTEGER;
ALTER TABLE incidents ADD COLUMN merged_into INTEGER REFERENCES incidents(number);

-- `round` goes up whenever this person's rules start over on this incident.
CREATE TABLE incident_assignees (
    incident    INTEGER NOT NULL REFERENCES incidents(number),
    person_id   INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    assigned_at INTEGER NOT NULL,
    round       INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (incident, person_id)
);
CREATE INDEX incident_assignees_person ON incident_assignees (person_id);

CREATE TABLE contact_methods (
    id           INTEGER PRIMARY KEY,
    person_id    INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL CHECK (kind IN ('desktop', 'push', 'notify', 'script')),
    name         TEXT NOT NULL,
    -- A desktop's agent ID, or the HA service or script, e.g. notify.mobile_app_dylans_iphone.
    address      TEXT NOT NULL DEFAULT '',
    created_at   INTEGER NOT NULL,
    last_used_at INTEGER
);
CREATE INDEX contact_methods_person ON contact_methods (person_id);

-- A rule names one contact method, or (contact_method_id NULL) every
-- contact method of `kind` the person has, which is how the defaults work.
CREATE TABLE notification_rules (
    id                INTEGER PRIMARY KEY,
    person_id         INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    urgency           TEXT NOT NULL CHECK (urgency IN ('high', 'low')),
    delay_min         INTEGER NOT NULL DEFAULT 0 CHECK (delay_min BETWEEN 0 AND 1440),
    contact_method_id INTEGER REFERENCES contact_methods(id) ON DELETE CASCADE,
    kind              TEXT NOT NULL CHECK (kind IN ('desktop', 'push', 'notify', 'script')),
    style             TEXT NOT NULL,
    repeat_min        INTEGER NOT NULL DEFAULT 0,
    -- Comma-separated signals, `!` for "not": e.g. "home,!at_computer".
    conditions        TEXT NOT NULL DEFAULT '',
    created_at        INTEGER NOT NULL
);
CREATE INDEX notification_rules_person ON notification_rules (person_id, urgency);

CREATE TABLE jobs (
    id        INTEGER PRIMARY KEY,
    due_at    INTEGER NOT NULL,
    kind      TEXT NOT NULL CHECK (kind IN ('start', 'escalate', 'rule', 'ack_timeout', 'snooze_end', 'auto_resolve')),
    incident  INTEGER NOT NULL REFERENCES incidents(number),
    epoch     INTEGER NOT NULL,
    esc_step  INTEGER NOT NULL DEFAULT 0,
    person_id INTEGER,
    rule_id   INTEGER,
    round     INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX jobs_due ON jobs (due_at);

-- One notification and its result: sent, failed, skipped or not_connected.
CREATE TABLE deliveries (
    id                INTEGER PRIMARY KEY,
    incident          INTEGER NOT NULL REFERENCES incidents(number),
    person_id         INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    contact_method_id INTEGER REFERENCES contact_methods(id) ON DELETE SET NULL,
    rule_id           INTEGER REFERENCES notification_rules(id) ON DELETE SET NULL,
    label             TEXT NOT NULL,
    at                INTEGER NOT NULL,
    result            TEXT NOT NULL CHECK (result IN ('sent', 'failed', 'skipped', 'not_connected')),
    reason            TEXT
);
CREATE INDEX deliveries_incident ON deliveries (incident, at);
CREATE INDEX deliveries_person ON deliveries (person_id, at);

CREATE TABLE maintenance_windows (
    id          INTEGER PRIMARY KEY,
    description TEXT NOT NULL DEFAULT '',
    start_at    INTEGER NOT NULL,
    end_at      INTEGER NOT NULL,
    created_by  INTEGER REFERENCES people(id) ON DELETE SET NULL,
    created_at  INTEGER NOT NULL
);

CREATE TABLE maintenance_services (
    window_id  INTEGER NOT NULL REFERENCES maintenance_windows(id) ON DELETE CASCADE,
    service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    PRIMARY KEY (window_id, service_id)
);

-- New alerts that arrived during a maintenance window (V21).
CREATE TABLE suppressed_alerts (
    id             INTEGER PRIMARY KEY,
    service_id     INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    integration_id INTEGER REFERENCES integrations(id) ON DELETE SET NULL,
    window_id      INTEGER REFERENCES maintenance_windows(id) ON DELETE SET NULL,
    dedup_key      TEXT NOT NULL,
    title          TEXT NOT NULL,
    source         TEXT NOT NULL,
    severity       TEXT,
    at             INTEGER NOT NULL
);
CREATE INDEX suppressed_alerts_service ON suppressed_alerts (service_id, at);
