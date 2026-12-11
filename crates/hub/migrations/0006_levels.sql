-- One urgency in three levels replaces urgency and priority, and drills go
-- (V43, V44, V45). SQLite can't change a CHECK constraint, so incidents,
-- services and notification rules are rebuilt the way SQLite's docs give
-- (https://www.sqlite.org/lang_altertable.html#otheralter). db::migrate
-- turns foreign keys off around every migration and checks them after.

CREATE TABLE incidents_new (
    number             INTEGER PRIMARY KEY,
    service_id         INTEGER NOT NULL REFERENCES services(id),
    title              TEXT NOT NULL,
    status             TEXT NOT NULL CHECK (status IN ('triggered', 'acknowledged', 'resolved')),
    urgency            TEXT NOT NULL CHECK (urgency IN ('emergency', 'urgent', 'low')),
    created_at         INTEGER NOT NULL,
    acknowledged_at    INTEGER,
    acknowledged_by    INTEGER REFERENCES people(id),
    resolved_at        INTEGER,
    last_note          TEXT,
    policy_id          INTEGER REFERENCES escalation_policies(id) ON DELETE SET NULL,
    layer              INTEGER NOT NULL DEFAULT 0,
    cycle              INTEGER NOT NULL DEFAULT 0,
    started            INTEGER NOT NULL DEFAULT 0,
    epoch              INTEGER NOT NULL DEFAULT 0,
    esc_step           INTEGER NOT NULL DEFAULT 0,
    next_escalation_at INTEGER,
    snoozed_until      INTEGER,
    merged_into        INTEGER REFERENCES incidents(number)
);
-- High urgency with P1 or P2 was red: that's an emergency now.
INSERT INTO incidents_new
SELECT number, service_id, title, status,
       CASE WHEN urgency = 'low' THEN 'low'
            WHEN priority IS NOT NULL AND priority <= 2 THEN 'emergency'
            ELSE 'urgent' END,
       created_at, acknowledged_at, acknowledged_by, resolved_at, last_note,
       policy_id, layer, cycle, started, epoch, esc_step, next_escalation_at,
       snoozed_until, merged_into
FROM incidents;
DROP TABLE incidents;
ALTER TABLE incidents_new RENAME TO incidents;
CREATE INDEX incidents_open ON incidents (status, created_at);
CREATE INDEX incidents_service ON incidents (service_id, created_at);

CREATE TABLE services_new (
    id                INTEGER PRIMARY KEY,
    name              TEXT NOT NULL UNIQUE COLLATE NOCASE,
    description       TEXT NOT NULL DEFAULT '',
    default_urgency   TEXT NOT NULL DEFAULT 'urgent' CHECK (default_urgency IN ('emergency', 'urgent', 'low')),
    group_window_min  INTEGER NOT NULL DEFAULT 0,
    created_at        INTEGER NOT NULL,
    policy_id         INTEGER REFERENCES escalation_policies(id) ON DELETE SET NULL,
    trigger_delay_min INTEGER NOT NULL DEFAULT 0,
    ack_timeout_min   INTEGER NOT NULL DEFAULT 0,
    auto_resolve_min  INTEGER NOT NULL DEFAULT 0
);
INSERT INTO services_new
SELECT id, name, description, CASE default_urgency WHEN 'low' THEN 'low' ELSE 'urgent' END,
       group_window_min, created_at, policy_id, trigger_delay_min, ack_timeout_min, auto_resolve_min
FROM services;
DROP TABLE services;
ALTER TABLE services_new RENAME TO services;

CREATE TABLE notification_rules_new (
    id                INTEGER PRIMARY KEY,
    person_id         INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    urgency           TEXT NOT NULL CHECK (urgency IN ('emergency', 'urgent', 'low')),
    delay_min         INTEGER NOT NULL DEFAULT 0 CHECK (delay_min BETWEEN 0 AND 1440),
    contact_method_id INTEGER REFERENCES contact_methods(id) ON DELETE CASCADE,
    kind              TEXT NOT NULL CHECK (kind IN ('desktop', 'push', 'notify', 'script')),
    style             TEXT NOT NULL,
    repeat_min        INTEGER NOT NULL DEFAULT 0,
    conditions        TEXT NOT NULL DEFAULT '',
    created_at        INTEGER NOT NULL
);
-- A high-urgency rule keeps its id as an emergency rule and is copied as an
-- urgent one, so people are told about both exactly as before.
INSERT INTO notification_rules_new
SELECT id, person_id, CASE urgency WHEN 'low' THEN 'low' ELSE 'emergency' END,
       delay_min, contact_method_id, kind, style, repeat_min, conditions, created_at
FROM notification_rules;
INSERT INTO notification_rules_new
    (person_id, urgency, delay_min, contact_method_id, kind, style, repeat_min, conditions, created_at)
SELECT person_id, 'urgent', delay_min, contact_method_id, kind, style, repeat_min, conditions, created_at
FROM notification_rules WHERE urgency = 'high';
DROP TABLE notification_rules;
ALTER TABLE notification_rules_new RENAME TO notification_rules;
CREATE INDEX notification_rules_person ON notification_rules (person_id, urgency);

-- Incidents opened from the drill page now read as opened by hand.
UPDATE alerts SET source = 'manual' WHERE source = 'drill';

-- A window can cover every service, including ones added later (V46).
ALTER TABLE maintenance_windows ADD COLUMN all_services INTEGER NOT NULL DEFAULT 0;

-- A note's writer can edit it (V47).
ALTER TABLE log_entries ADD COLUMN edited_at INTEGER;
