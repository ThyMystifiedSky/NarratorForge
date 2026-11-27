-- JSON describing the transcription check of a generation. NULL for rows made before it existed.
ALTER TABLE generations ADD COLUMN verification TEXT;
