# HTTP API

Base path `/api`. JSON in and out. Errors: `{"error": {"code", "message"}}`.

| Method and path | Purpose |
|---|---|
| `GET /health` | Liveness and version; no authentication |
| `POST /session` `{token}` | Exchange the API token for a session cookie |
| `GET /dashboard` | Counts, recent jobs, model and provider status |
| `GET /system` | Host, tools, data and model directories |
| `GET /gpus` | NVML snapshot |
| `GET /jobs?limit=` | Recent jobs |
| `GET /jobs/{id}` | Job and its state history |
| `POST /jobs/{id}/cancel` | Cancel a queued, running, failed or interrupted job |
| `POST /jobs/{id}/retry` | Requeue a failed, cancelled or interrupted job |
| `GET /models` | Pinned model status |
| `POST /models/{id}/download` | Queue a download (202) |
| `POST /models/{id}/verify` | Queue a checksum verification (202) |
| `GET /providers` | Capabilities, availability, loaded state |
| `POST /providers/unload` | Stop the model worker; 409 while a GPU job runs |
| `POST /speech` | Queue synthesis (202) |
| `GET /generations?limit=` | Generated clips with metrics |
| `GET /generations/{id}/audio` | WAV, with range requests |
| `GET /settings`, `PUT /settings` | Runtime settings |
| `GET /events` | Server-sent events |
| `GET /library/roots` | Folders the API may import from |
| `GET /library/browse?path=` | Folders and importable files inside a root |
| `POST /library/import` `{kind, path, copy?, title?}` | Queue an `audio` or `book` import |
| `GET /library/recordings`, `GET /library/recordings/{id}` | Audiobooks; files and chapters |
| `PUT /library/recordings/{id}/book` `{book_id}` | Link or unlink an ebook |
| `DELETE /library/recordings/{id}` | Remove from the library; originals stay |
| `GET /library/books`, `GET /library/books/{id}` | Ebooks and their sections |
| `GET /library/books/{id}/chapters/{n}` | One section's text |
| `POST /library/roots` `{path}`, `DELETE /library/roots?path=` | Add or stop listing a folder (local servers only) |
| `GET /library/folders?path=` | Folder names for the picker (local servers only) |
| `PATCH /library/recordings/{id}` `{narrator?, author?}` | Correct the credits; empty clears one |
| `POST /library/recordings/{id}/transcribe` | Queue transcription (202) |
| `POST /speech` also takes `voice_run`, `voice_step?` | Speak with a trained checkpoint |
| `GET /productions`, `POST /productions` `{book_id, chapters?, provider?, voice_run?, voice_description?, reference_sample_id?, consent?, ...}` | List; prepare a book (201) |
| `GET /productions/{id}`, `DELETE /productions/{id}` | Progress, jobs and exported files; delete with its audio |
| `POST /productions/{id}/render`, `POST /productions/{id}/export` `{format}` | Generate missing passages; export `m4b`, `mp3` or `flac` (202) |
| `POST /productions/{id}/voices` | Generate preview clips (202) |
| `POST /productions/{id}/voices/{key}/redo` | Choose a new take and mark that speaker's passages for regeneration |
| `GET /productions/{id}/voices/{key}/audio` | Play the current preview WAV, with range requests |
| `GET /productions/{id}/segments?status=&offset=&limit=` | Passages |
| `PATCH /productions/{id}/segments/{segment}` `{text?}`, `GET .../audio` | Redo a passage; its audio |
| `GET /productions/{id}/files/{format}/{name}` | Download an exported file |
| `GET /training`, `POST /training` `{dataset_id, name, config?}` | Runs, availability and default settings; start a run (202) |
| `GET /training/{id}`, `DELETE /training/{id}` | Run, job, checkpoints and loss curves; delete with its files |
| `POST /training/{id}/resume` | Continue from the last checkpoint (202) |
| `GET /datasets`, `POST /datasets` `{name, recording_ids, text_source?, min_secs?, max_secs?, min_confidence?}` | List; queue a build |
| `GET /datasets/{id}`, `DELETE /datasets/{id}` | One dataset; delete it and its export |
| `GET /datasets/{id}/samples?filter=&offset=&limit=` | `all`, `included` or `excluded` |
| `PATCH /samples/{id}` `{included?, corrected?}` | Review; empty `corrected` clears it |
| `GET /samples/{id}/audio` | The clip as FLAC, cut on demand |
| `POST /datasets/{id}/export` | Queue an export (202) |
| `DELETE /library/books/{id}` | Remove from the library; the original stays |

## `POST /speech`

```json
{
  "text": "Up to 2000 characters.",
  "voice_description": "optional, no parentheses, up to 200 characters",
  "cfg_value": 2.0,
  "inference_timesteps": 10,
  "seed": 42,
  "provider": "voxcpm2-native",
  "verify": true
}
```

Only `text` is required. `verify` defaults to the `verify_speech` setting; `true` makes an
unavailable check an error.

Each generation carries `verification`: `status` (`passed`, `needs_review`, `not_checked`),
`reason`, `takes` (seed, what was heard, word counts) and `kept`. The stored request's seed
is the kept take's. `GET /providers` also returns `transcriber` status. Unknown fields are rejected. Reference audio is not accepted over
HTTP until a validated upload path with consent capture exists.

## Series and characters

| Route | Purpose |
|---|---|
| `GET /llm` | The configured language model server, whether it answers, and its models |
| `GET, POST /series`, `DELETE /series/{id}` | Series |
| `PUT /library/books/{id}/series` | `{series_id, number}` |
| `GET, POST /series/{id}/characters` | The cast |
| `PATCH, DELETE /characters/{id}` | `{name, aliases, description, voice_description}` |
| `POST /characters/{id}/merge` | `{into}` |
| `POST /library/books/{id}/analyze` | `{restart}`; queues a `character_analysis` job |
| `GET /library/books/{id}/quotes` | `chapter`, `unknown`, `offset`, `limit`; with text around each |
| `PATCH /quotes/{id}` | `{character_id}`, null for unknown |

Settings gained `llm_url`, `llm_model` and `llm_allow_remote`.

## Events

Each message is JSON with a `type`: `job` (the full job), `worker_log`, or
`generation_created`. A named `resync` event means the client missed messages and should
reload.

There is no API versioning yet; the web UI ships with the server.
