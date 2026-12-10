-- Narrator profiles. Recordings, datasets, training runs and productions keep naming their
-- narrator as text; a profile matches them by name, ignoring case.
CREATE TABLE narrators (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL UNIQUE COLLATE NOCASE,
    notes      TEXT NOT NULL DEFAULT '',  -- voice, pace and style, in the owner's words
    created_at INTEGER NOT NULL
) STRICT;

-- Consent to adapt a model to a narrator's voice. Records are never edited: a withdrawal is
-- stamped on the record, and a new grant is a new record, so the history stays readable.
CREATE TABLE narrator_consents (
    id           TEXT PRIMARY KEY,
    narrator_id  TEXT NOT NULL REFERENCES narrators(id) ON DELETE CASCADE,
    granted_by   TEXT NOT NULL,     -- the narrator, or who holds the rights to their voice
    granted_on   TEXT NOT NULL,     -- YYYY-MM-DD, as the consent states it
    scope        TEXT NOT NULL,     -- what was agreed to
    evidence     TEXT NOT NULL,     -- where the written consent is kept
    recorded_at  INTEGER NOT NULL,
    withdrawn_at INTEGER
) STRICT;

CREATE INDEX narrator_consents_narrator ON narrator_consents(narrator_id, recorded_at);
