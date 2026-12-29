-- One consented recording sample per character. A deleted dataset clears the choice.
ALTER TABLE characters ADD COLUMN reference_sample_id TEXT
    REFERENCES samples(id) ON DELETE SET NULL;

CREATE INDEX characters_reference_sample ON characters(reference_sample_id)
    WHERE reference_sample_id IS NOT NULL;
