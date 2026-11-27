-- A dataset trains one voice, so it belongs to a narrator.
ALTER TABLE datasets ADD COLUMN narrator TEXT;
-- Where the sample text came from: the linked ebook, or the transcript alone.
ALTER TABLE datasets ADD COLUMN text_source TEXT NOT NULL DEFAULT 'ebook'
    CHECK (text_source IN ('ebook', 'transcript'));
