CREATE TABLE series_narrators (
    series_id TEXT PRIMARY KEY REFERENCES series(id) ON DELETE CASCADE,
    run_id TEXT NOT NULL REFERENCES training_runs(id) ON DELETE CASCADE,
    step INTEGER NOT NULL
) STRICT;
