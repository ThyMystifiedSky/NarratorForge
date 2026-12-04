CREATE TABLE listening_checks (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES training_runs(id) ON DELETE CASCADE,
    sample_id TEXT NOT NULL REFERENCES samples(id) ON DELETE CASCADE,
    job_a TEXT NOT NULL REFERENCES jobs(id),
    job_b TEXT NOT NULL REFERENCES jobs(id),
    choice TEXT CHECK (choice IN ('A', 'B', 'tie'))
) STRICT;
CREATE INDEX listening_checks_by_run ON listening_checks(run_id, id);
