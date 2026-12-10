-- Phase 5: personal API tokens for the scripts API (docs/api.md).
-- Only a hash is kept; the token is shown once when it's made.

CREATE TABLE api_tokens (
    id           INTEGER PRIMARY KEY,
    person_id    INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    token_hash   TEXT NOT NULL UNIQUE,
    created_at   INTEGER NOT NULL,
    last_used_at INTEGER
);
CREATE INDEX api_tokens_person ON api_tokens (person_id);

-- Nightly backups (install.md): when the last one ran, and how it went.
CREATE TABLE upkeep (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    ran_at     INTEGER NOT NULL,
    file       TEXT,
    error      TEXT
);
