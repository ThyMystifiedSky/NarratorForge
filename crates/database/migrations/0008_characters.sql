-- Characters belong to a series, so that they carry from one book to the next. Quotes are
-- stretches of a book's text with who speaks them; the text itself is never changed.
CREATE TABLE series (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL UNIQUE COLLATE NOCASE,
    created_at INTEGER NOT NULL
) STRICT;

ALTER TABLE books ADD COLUMN series_id TEXT REFERENCES series (id) ON DELETE SET NULL;
ALTER TABLE books ADD COLUMN series_number REAL;

CREATE TABLE characters (
    id                TEXT PRIMARY KEY,
    series_id         TEXT NOT NULL REFERENCES series (id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    aliases           TEXT NOT NULL,             -- JSON array
    description       TEXT NOT NULL DEFAULT '',
    voice_description TEXT NOT NULL DEFAULT '',
    created_at        INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX characters_by_name ON characters (series_id, name COLLATE NOCASE);

CREATE TABLE quotes (
    id           TEXT PRIMARY KEY,
    book_id      TEXT NOT NULL REFERENCES books (id) ON DELETE CASCADE,
    chapter      INTEGER NOT NULL,
    position     INTEGER NOT NULL,               -- order within the chapter
    start_byte   INTEGER NOT NULL,               -- in the chapter's text
    end_byte     INTEGER NOT NULL,
    text         TEXT NOT NULL,
    character_id TEXT REFERENCES characters (id) ON DELETE SET NULL,
    confidence   REAL NOT NULL DEFAULT 0,
    -- `user` rows are corrections and are never overwritten by analysis.
    source       TEXT NOT NULL CHECK (source IN ('model', 'user')),
    UNIQUE (book_id, chapter, position)
) STRICT;

CREATE INDEX quotes_by_character ON quotes (character_id);

CREATE TABLE analyzed_chapters (
    book_id     TEXT NOT NULL REFERENCES books (id) ON DELETE CASCADE,
    chapter     INTEGER NOT NULL,
    model       TEXT NOT NULL,
    analyzed_at INTEGER NOT NULL,
    PRIMARY KEY (book_id, chapter)
) STRICT;
