# 0003: Pinned, checksum-verified model storage

**Decision.** Rust manages models. Each has a pinned revision and per-file SHA-256. An existing
Hugging Face snapshot of that revision is reused read-only; otherwise files are downloaded to
the NarratorForge models directory. Repository code files are not fetched.

**Why.** Reproducibility, no silent updates, no duplicate downloads, no remote code.

**Consequences.** Updating a model is a code change. The first hash of about 5 GB takes a
moment.
