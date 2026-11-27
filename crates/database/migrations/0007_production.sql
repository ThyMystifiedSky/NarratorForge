-- A production turns one book into audio, one passage at a time, so that it can stop and
-- continue and single passages can be redone.
CREATE TABLE productions (
    id         TEXT PRIMARY KEY,
    title      TEXT NOT NULL,
    author     TEXT,
    narrator   TEXT NOT NULL,   -- how the voice is credited in exports
    settings   TEXT NOT NULL,   -- JSON: engine, voice and generation settings
    render_job TEXT,
    export_job TEXT,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE segments (
    id            TEXT PRIMARY KEY,
    production_id TEXT NOT NULL REFERENCES productions (id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    chapter       INTEGER NOT NULL,
    chapter_title TEXT NOT NULL,
    ends_paragraph INTEGER NOT NULL,
    text          TEXT NOT NULL,
    status        TEXT NOT NULL CHECK (status IN
                    ('pending', 'passed', 'needs_review', 'not_checked', 'failed')),
    audio         TEXT,          -- file name inside the production's folder
    duration_secs REAL,
    heard         TEXT,
    error         TEXT,
    -- Raised each time the user asks for a different take.
    takes_asked   INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE INDEX segments_by_production ON segments (production_id, position);
