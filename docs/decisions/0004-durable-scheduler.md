# 0004: SQLite-backed scheduler, no automatic re-runs

**Decision.** Job state lives in SQLite with an explicit state machine. One process owns a data
directory. Jobs found running at startup are marked interrupted and wait for the user.

**Why.** Re-running expensive or partly applied work without being asked is worse than asking.

**Consequences.** After a crash the user retries. Resumable pipelines (production, training)
will need their own checkpoints on top.
