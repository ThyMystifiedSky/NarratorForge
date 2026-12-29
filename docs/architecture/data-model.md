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
| `datasets`, `samples` | Dataset snapshots with sources, settings, samples and review |
| `training_runs`, `training_metrics` | LoRA runs and their measurements |
| `productions`, `segments` | Audiobooks being made, passage by passage |
| `word_checks`, `word_hearings` | Words checked by ear, the readings accepted, and what was heard where each take says the word |
| `series`, `characters` | Books grouped, and the cast they share |
| `quotes`, `analyzed_chapters` | Who speaks each quote, and what has been read |
| `narrators`, `narrator_consents` | Narrator profiles, matched to other tables by name, and their consent history |

Features still to come arrive as new migrations. The sample metadata that is still missing is
listed in the [project plan](../development/roadmap.md).
