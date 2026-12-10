-- Quality review: how a flagged passage was settled, and the book's own wording of a passage
-- whose text was changed, so the change can be seen and undone.
ALTER TABLE segments ADD COLUMN review_note TEXT
    CHECK (review_note IN ('kept', 'names'));
ALTER TABLE segments ADD COLUMN original_text TEXT;
