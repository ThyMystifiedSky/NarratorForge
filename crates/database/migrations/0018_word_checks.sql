-- Word checks: a word a person listens for in every passage that says it, and which
-- recognizer readings of it count as right.
CREATE TABLE word_checks (
    production_id TEXT NOT NULL REFERENCES productions (id) ON DELETE CASCADE,
    word          TEXT NOT NULL COLLATE NOCASE,
    accepted      TEXT NOT NULL,  -- JSON array of reading keys that sound right
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (production_id, word)
) STRICT;

-- What a recognizer that was not told the name heard where a passage says the word, for
-- one take of that passage, and a person's verdict on that take.
CREATE TABLE word_hearings (
    segment_id  TEXT NOT NULL REFERENCES segments (id) ON DELETE CASCADE,
    word        TEXT NOT NULL COLLATE NOCASE,
    takes_asked INTEGER NOT NULL,
    occurrences TEXT NOT NULL,    -- JSON [{heard, start_secs, end_secs}]
    verdict     TEXT CHECK (verdict IN ('right', 'wrong')),
    PRIMARY KEY (segment_id, word)
) STRICT;
