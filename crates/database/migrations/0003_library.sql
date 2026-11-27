-- Imported source material. Originals are referenced or copied, never modified.
CREATE TABLE books (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    authors     TEXT NOT NULL,           -- JSON array
    language    TEXT,
    path        TEXT NOT NULL,
    sha256      TEXT NOT NULL UNIQUE,
    size_bytes  INTEGER NOT NULL,
    managed     INTEGER NOT NULL,        -- 1: path is a copy NarratorForge owns
    imported_at INTEGER NOT NULL
) STRICT;

CREATE TABLE book_chapters (
    book_id  TEXT NOT NULL REFERENCES books (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    title    TEXT,
    text     TEXT NOT NULL,
    words    INTEGER NOT NULL,
    PRIMARY KEY (book_id, position)
) STRICT;

CREATE TABLE recordings (
    id            TEXT PRIMARY KEY,
    title         TEXT NOT NULL,
    author        TEXT,
    narrator      TEXT,
    duration_secs REAL NOT NULL,
    size_bytes    INTEGER NOT NULL,
    managed       INTEGER NOT NULL,
    book_id       TEXT REFERENCES books (id) ON DELETE SET NULL,
    imported_at   INTEGER NOT NULL
) STRICT;

-- A recording is one file, or several played in order.
CREATE TABLE recording_files (
    recording_id  TEXT NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    path          TEXT NOT NULL,
    sha256        TEXT NOT NULL UNIQUE,
    size_bytes    INTEGER NOT NULL,
    duration_secs REAL NOT NULL,
    codec         TEXT NOT NULL,
    sample_rate   INTEGER NOT NULL,
    channels      INTEGER NOT NULL,
    bit_rate      INTEGER,
    PRIMARY KEY (recording_id, position)
) STRICT;

-- Times are relative to the chapter's own file.
CREATE TABLE recording_chapters (
    recording_id  TEXT NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    file_position INTEGER NOT NULL,
    title         TEXT,
    start_secs    REAL NOT NULL,
    end_secs      REAL NOT NULL,
    PRIMARY KEY (recording_id, position)
) STRICT;
