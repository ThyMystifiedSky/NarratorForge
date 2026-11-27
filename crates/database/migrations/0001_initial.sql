-- Timestamps are Unix milliseconds. Identifiers are UUID text.
CREATE TABLE settings (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE jobs (
    id               TEXT PRIMARY KEY,
    kind             TEXT NOT NULL,
    status           TEXT NOT NULL CHECK (status IN
                       ('queued', 'running', 'succeeded', 'failed', 'cancelled', 'interrupted')),
    priority         INTEGER NOT NULL DEFAULT 0,
    params           TEXT NOT NULL,
    result           TEXT,
    error            TEXT,
    progress         REAL NOT NULL DEFAULT 0,
    message          TEXT,
    attempts         INTEGER NOT NULL DEFAULT 0,
    max_attempts     INTEGER NOT NULL DEFAULT 1 CHECK (max_attempts >= 1),
    cancel_requested INTEGER NOT NULL DEFAULT 0,
    created_at       INTEGER NOT NULL,
    started_at       INTEGER,
    finished_at      INTEGER
) STRICT;

CREATE INDEX jobs_ready ON jobs (status, priority DESC, created_at);
CREATE INDEX jobs_recent ON jobs (created_at DESC);

CREATE TABLE job_dependencies (
    job_id     TEXT NOT NULL REFERENCES jobs (id) ON DELETE CASCADE,
    depends_on TEXT NOT NULL REFERENCES jobs (id) ON DELETE CASCADE,
    PRIMARY KEY (job_id, depends_on),
    CHECK (job_id <> depends_on)
) STRICT;

CREATE TABLE job_transitions (
    seq         INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id      TEXT NOT NULL REFERENCES jobs (id) ON DELETE CASCADE,
    from_status TEXT,
    to_status   TEXT NOT NULL,
    note        TEXT,
    at          INTEGER NOT NULL
) STRICT;

CREATE INDEX job_transitions_job ON job_transitions (job_id, seq);

CREATE TABLE generations (
    id             TEXT PRIMARY KEY,
    job_id         TEXT NOT NULL UNIQUE REFERENCES jobs (id) ON DELETE CASCADE,
    provider       TEXT NOT NULL,
    model_id       TEXT NOT NULL,
    model_revision TEXT NOT NULL,
    request        TEXT NOT NULL,
    -- Relative to the artifacts directory.
    audio_path     TEXT NOT NULL,
    sample_rate    INTEGER NOT NULL,
    channels       INTEGER NOT NULL,
    duration_secs  REAL NOT NULL,
    metrics        TEXT NOT NULL,
    created_at     INTEGER NOT NULL
) STRICT;

CREATE INDEX generations_recent ON generations (created_at DESC);
