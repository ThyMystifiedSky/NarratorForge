-- A training run: what it learns from and with which settings. Its jobs say how it went.
CREATE TABLE training_runs (
    id             TEXT PRIMARY KEY,
    name           TEXT NOT NULL,
    narrator       TEXT NOT NULL,
    -- Plain text: a run remains a record after its dataset is deleted.
    dataset_id     TEXT NOT NULL,
    dataset_name   TEXT NOT NULL,
    model_revision TEXT NOT NULL,
    config         TEXT NOT NULL,   -- JSON
    job_id         TEXT,            -- the latest attempt
    created_at     INTEGER NOT NULL
) STRICT;

CREATE TABLE training_metrics (
    run_id TEXT NOT NULL REFERENCES training_runs (id) ON DELETE CASCADE,
    split  TEXT NOT NULL,
    name   TEXT NOT NULL,
    step   INTEGER NOT NULL,
    value  REAL NOT NULL,
    PRIMARY KEY (run_id, split, name, step)
) STRICT;
