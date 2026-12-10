-- Home Assistant (docs/v2/homeassistant.md): the one connection, and where
-- each person's presence comes from.

CREATE TABLE ha_link (
    id                  INTEGER PRIMARY KEY CHECK (id = 1),
    -- The one-time connection token shown on the hub page, and when it lapses.
    setup_hash          TEXT,
    setup_expires_at    INTEGER,
    -- The long-lived token the integration swapped it for.
    token_hash          TEXT,
    connected_at        INTEGER,
    last_seen_at        INTEGER,
    ha_version          TEXT,
    integration_version TEXT,
    -- The last catalog HA sent: notify services, scripts and entities.
    catalog             TEXT NOT NULL DEFAULT '{}'
);
INSERT INTO ha_link (id) VALUES (1);

CREATE TABLE presence_sources (
    person_id  INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    signal     TEXT NOT NULL CHECK (signal IN ('home', 'awake', 'in_meeting')),
    entity_id  TEXT NOT NULL,
    -- Comma-separated states that count as "yes", e.g. "home" or "on".
    yes_states TEXT NOT NULL,
    PRIMARY KEY (person_id, signal)
);
