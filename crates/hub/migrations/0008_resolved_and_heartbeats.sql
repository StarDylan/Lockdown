-- Rules for when an incident resolves (V59), and integrations that are
-- expected to send something every so often or only send heartbeats (V61).

-- A rule's `urgency` column also takes 'resolved': the Resolved list.
-- SQLite can't change a CHECK constraint, so the table is rebuilt the way
-- SQLite's docs give, as in 0006. db::migrate turns foreign keys off around
-- every migration and checks them after.
CREATE TABLE notification_rules_new (
    id                INTEGER PRIMARY KEY,
    person_id         INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    urgency           TEXT NOT NULL CHECK (urgency IN ('emergency', 'urgent', 'low', 'resolved')),
    delay_min         INTEGER NOT NULL DEFAULT 0 CHECK (delay_min BETWEEN 0 AND 1440),
    contact_method_id INTEGER REFERENCES contact_methods(id) ON DELETE CASCADE,
    kind              TEXT NOT NULL CHECK (kind IN ('desktop', 'push', 'notify', 'script')),
    style             TEXT NOT NULL,
    repeat_min        INTEGER NOT NULL DEFAULT 0,
    conditions        TEXT NOT NULL DEFAULT '',
    created_at        INTEGER NOT NULL,
    if_unknown        TEXT NOT NULL DEFAULT 'notify' CHECK (if_unknown IN ('notify', 'wait'))
);
INSERT INTO notification_rules_new
SELECT id, person_id, urgency, delay_min, contact_method_id, kind, style, repeat_min,
       conditions, created_at, if_unknown
FROM notification_rules;
DROP TABLE notification_rules;
ALTER TABLE notification_rules_new RENAME TO notification_rules;
CREATE INDEX notification_rules_person ON notification_rules (person_id, urgency);

-- Everyone starts with the new person's Resolved rules: every desktop as a
-- banner, and a quiet push when they're not at a computer.
INSERT INTO notification_rules (person_id, urgency, kind, style, conditions, created_at)
SELECT id, 'resolved', 'desktop', 'banner', '', CAST(strftime('%s', 'now') AS INTEGER) * 1000
FROM people;
INSERT INTO notification_rules (person_id, urgency, kind, style, conditions, created_at)
SELECT id, 'resolved', 'push', 'quiet', '!at_computer', CAST(strftime('%s', 'now') AS INTEGER) * 1000
FROM people;

-- The hourly health check fails when an integration has sent nothing for
-- longer than this (0 is off).
ALTER TABLE integrations ADD COLUMN expect_every_hours INTEGER NOT NULL DEFAULT 0
    CHECK (expect_every_hours BETWEEN 0 AND 720);
-- Its events only show it's alive: they open no incidents.
ALTER TABLE integrations ADD COLUMN heartbeat_only INTEGER NOT NULL DEFAULT 0;
