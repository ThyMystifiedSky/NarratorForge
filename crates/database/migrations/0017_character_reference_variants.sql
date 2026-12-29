-- The character's existing sample remains the default. Each delivery can have a second choice.
CREATE TABLE character_reference_variants (
    character_id TEXT NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
    delivery TEXT NOT NULL CHECK (delivery IN ('statement', 'question', 'exclamation', 'hesitation')),
    sample_id TEXT NOT NULL REFERENCES samples(id) ON DELETE CASCADE,
    PRIMARY KEY (character_id, delivery)
) STRICT;

CREATE INDEX character_reference_variants_sample ON character_reference_variants(sample_id);
