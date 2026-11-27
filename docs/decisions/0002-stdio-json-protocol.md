# 0002: Newline-delimited JSON over stdio

**Decision.** Local workers speak a versioned NDJSON protocol on stdin/stdout, one request at
a time. Large data is passed as file paths.

**Why.** No ports, no network exposure, lifetime tied to the parent, easy to test with fakes.

**Consequences.** Remote workers need another, authenticated transport. On Windows the pipe
must be moved off descriptor 0, or native imports deadlock. Heartbeats alone do not detect a
hung request, so each request also has a time limit.
