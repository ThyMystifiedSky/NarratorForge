CREATE TABLE checkpoint_guidance (
    run_id TEXT NOT NULL REFERENCES training_runs(id) ON DELETE CASCADE,
    step INTEGER NOT NULL,
    inference_steps INTEGER NOT NULL CHECK(inference_steps BETWEEN 4 AND 50),
    guidance REAL NOT NULL CHECK(guidance BETWEEN 1 AND 5),
    PRIMARY KEY(run_id, step, inference_steps)
) STRICT;
