-- Escalation policies and personal notification rules, PagerDuty-style
-- (D55). Replaces chains, Grafana route steps and route settings.

-- Four levels instead of five: E (4), P1 (3), P2 (2), P3 (1).
-- Old 5 Emergency → E, 4 Critical → P1, 3 Warning → P2, 2 Notice and 1 Info → P3.
UPDATE alarms SET level = MAX(level - 1, 1), original_level = MAX(original_level - 1, 1);
UPDATE deliveries SET level = MAX(level - 1, 1);

DROP TABLE chains;
DROP TABLE route_settings;

-- Who an alarm goes to, and when it moves on. `layers_json` is a list of
-- {"targets": [...], "after_minutes": N}: the layer's people are notified,
-- and if nobody has acknowledged N minutes later the next layer runs.
CREATE TABLE escalation_policies (
    id          INTEGER PRIMARY KEY,
    slug        TEXT NOT NULL UNIQUE,      -- the `policy` label value
    name        TEXT NOT NULL,
    layers_json TEXT NOT NULL,
    builtin     INTEGER NOT NULL DEFAULT 0
);

-- How each person is told, per level: "right away, push my phone; after
-- 5 minutes, push it again". Nothing repeats beyond these rules.
CREATE TABLE notification_rules (
    id            INTEGER PRIMARY KEY,
    person_id     TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    level         INTEGER NOT NULL,        -- 1 P3 … 4 E
    delay_minutes INTEGER NOT NULL DEFAULT 0,
    channel       TEXT NOT NULL            -- phone | desktop
);
CREATE INDEX notification_rules_person ON notification_rules(person_id, level);
-- Set once a person's default rules have been written.
ALTER TABLE people ADD COLUMN rules_seeded INTEGER NOT NULL DEFAULT 0;

-- Alarms follow a policy's layers instead of a route's steps.
ALTER TABLE alarms RENAME COLUMN route TO policy;
ALTER TABLE alarms RENAME COLUMN current_step TO current_layer;
ALTER TABLE alarms DROP COLUMN waiting;
ALTER TABLE alarms DROP COLUMN repeat_interval_ms;
-- One shared note per alarm, editable at any time (D57).
ALTER TABLE alarms ADD COLUMN note TEXT;
-- The old ready-made routes with a policy of the same name keep it.
UPDATE alarms SET policy = 'household'
WHERE policy NOT IN ('household', 'personal', 'with-backup', 'admin', 'critical');

ALTER TABLE deliveries RENAME COLUMN step TO layer;

-- Everyone an alarm's layers have reached, so each person's rules start
-- once per alarm.
CREATE TABLE alarm_people (
    alarm_id   INTEGER NOT NULL REFERENCES alarms(id) ON DELETE CASCADE,
    person_id  TEXT NOT NULL,
    layer      INTEGER NOT NULL,
    reached_at INTEGER NOT NULL,
    PRIMARY KEY (alarm_id, person_id)
);
INSERT INTO alarm_people (alarm_id, person_id, layer, reached_at)
SELECT alarm_id, person_id, MIN(layer), MIN(sent_at) FROM deliveries GROUP BY alarm_id, person_id;

-- Old timers belong to the old routes.
DELETE FROM timers;
DELETE FROM settings WHERE key IN ('seeded', 'routes_seeded');
