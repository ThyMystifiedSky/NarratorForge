-- One row per transcribed audio chapter, so transcription can resume where it stopped.
CREATE TABLE transcripts (
    recording_id     TEXT NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    chapter_position INTEGER NOT NULL,
    words            TEXT NOT NULL,   -- JSON array of timed words, times within the file
    model_revision   TEXT NOT NULL,
    created_at       INTEGER NOT NULL,
    PRIMARY KEY (recording_id, chapter_position)
) STRICT;

-- A dataset is a snapshot: what went in, with which settings, and the samples it produced.
CREATE TABLE datasets (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    options    TEXT NOT NULL,         -- JSON segmentation settings
    sources    TEXT NOT NULL,         -- JSON: recordings, books, content hashes, model revision
    created_at INTEGER NOT NULL,
    exported_at INTEGER
) STRICT;

CREATE TABLE samples (
    id            TEXT PRIMARY KEY,
    dataset_id    TEXT NOT NULL REFERENCES datasets (id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    -- Kept as plain text: a dataset survives removal of its recording as a record of lineage.
    recording_id  TEXT NOT NULL,
    section       INTEGER NOT NULL,
    chapter       INTEGER NOT NULL,
    file_position INTEGER NOT NULL,
    start_secs    REAL NOT NULL,
    end_secs      REAL NOT NULL,
    text          TEXT NOT NULL,      -- as written in the book
    heard         TEXT NOT NULL,      -- as transcribed
    corrected     TEXT,               -- the user's text, used instead of `text` when set
    differences   TEXT NOT NULL,
    confidence    REAL NOT NULL,
    rejection     TEXT,
    included      INTEGER NOT NULL,
    split         TEXT NOT NULL CHECK (split IN ('train', 'validation'))
) STRICT;

CREATE INDEX samples_by_dataset ON samples (dataset_id, position);
