-- Which character's voice reads a passage; NULL is the narrator.
ALTER TABLE segments ADD COLUMN speaker TEXT;
