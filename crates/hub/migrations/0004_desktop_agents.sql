-- Phase 4: paired computers (docs/v2/clients.md). Each one is also a
-- `desktop` contact method whose address is the device's ID.

CREATE TABLE devices (
    id              TEXT PRIMARY KEY,
    person_id       INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    name            TEXT NOT NULL,
    os              TEXT,
    token_hash      TEXT NOT NULL UNIQUE,
    version         TEXT,
    has_stream_deck INTEGER NOT NULL DEFAULT 0,
    paired_at       INTEGER NOT NULL,
    last_seen_at    INTEGER
);
CREATE INDEX devices_person ON devices (person_id);
