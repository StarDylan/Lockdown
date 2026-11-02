-- The hub web page (D44, D45).

-- Presence can come from any HA entity, with the states that count as "yes".
ALTER TABLE people ADD COLUMN ha_home_entity TEXT;            -- e.g. person.dylan, binary_sensor.dylan_home
ALTER TABLE people ADD COLUMN home_states TEXT NOT NULL DEFAULT 'home';
ALTER TABLE people ADD COLUMN awake_states TEXT NOT NULL DEFAULT 'off';  -- the Focus sensor is off while awake
ALTER TABLE people ADD COLUMN meeting_states TEXT NOT NULL DEFAULT 'on';
UPDATE people SET ha_home_entity = ha_person_entity;

-- Sign-in is through Dylan's OIDC provider (D46). A person is linked to
-- the provider's `sub` the first time they sign in.
ALTER TABLE people ADD COLUMN oidc_subject TEXT;
CREATE UNIQUE INDEX people_oidc_subject ON people(oidc_subject);

-- Sign-in sessions. Only a hash of the cookie is stored.
CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    person_id  TEXT NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);

DELETE FROM settings WHERE key = 'api_token';
