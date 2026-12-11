-- Presence conditions on escalation policy layers, a choice of what an
-- unknown signal means on layers and rules, and the people and rules held
-- until presence is known (notifications.md, V58).

-- Comma-separated signals, `!` for "not", as on notification rules.
ALTER TABLE policy_layers ADD COLUMN conditions TEXT NOT NULL DEFAULT '';
-- What an unknown signal does: notify anyway, or wait until it's known.
ALTER TABLE policy_layers ADD COLUMN if_unknown TEXT NOT NULL DEFAULT 'notify'
    CHECK (if_unknown IN ('notify', 'wait'));
ALTER TABLE notification_rules ADD COLUMN if_unknown TEXT NOT NULL DEFAULT 'notify'
    CHECK (if_unknown IN ('notify', 'wait'));

-- Waiting for someone's presence to be known. A `layer` hold assigns the
-- person once its layer's conditions are met (`layer` is the position in
-- the incident's policy, read again when it's released); a `rule` hold runs
-- the rule once, if the assignee's `round` and the incident's `epoch` still
-- match. The timer loop checks them every second.
CREATE TABLE held (
    id        INTEGER PRIMARY KEY,
    incident  INTEGER NOT NULL REFERENCES incidents(number),
    person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    kind      TEXT NOT NULL CHECK (kind IN ('layer', 'rule')),
    layer     INTEGER NOT NULL DEFAULT 0,
    rule_id   INTEGER REFERENCES notification_rules(id) ON DELETE CASCADE,
    epoch     INTEGER NOT NULL DEFAULT 0,
    round     INTEGER NOT NULL DEFAULT 0,
    since     INTEGER NOT NULL,
    -- Set once the timeline has said it's waiting.
    waiting   INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX held_one ON held (incident, person_id, kind, layer, COALESCE(rule_id, 0));
