# Data model

SQLite in WAL mode; schema in `crates/database/migrations`. Timestamps are Unix
milliseconds, identifiers UUIDv7 text.

| Table | Contents |
|---|---|
| `settings` | Runtime settings as JSON |
| `jobs` | Kind, status, priority, parameters, result, progress, attempts |
| `job_dependencies` | A job runs only after its dependencies succeed |
| `job_transitions` | State history |
| `generations` | Request, model revision, artifact path, audio properties, metrics, word check |

| `recordings`, `recording_files`, `recording_chapters` | Imported audiobooks |
| `books`, `book_chapters` | Imported ebooks and their text |

| `transcripts` | Timed words per audio chapter |
| `productions`, `segments` | Audiobooks being made, passage by passage |
| `training_runs`, `training_metrics` | LoRA runs and their measurements |
| `series`, `characters` | Books grouped, and the cast they share |
| `quotes`, `analyzed_chapters` | Who speaks each quote, and what has been read |
| `datasets`, `samples` | Dataset snapshots with sources, settings, samples and review |

Experiments have no tables yet.
They arrive as new migrations with their features. The intended sample fields are in
[planned designs](planned.md).
