# HTTP API

Base path `/api`. JSON in and out. Errors: `{"error": {"code", "message"}}`.

| Method and path | Purpose |
|---|---|
| `GET /training/{id}/checks` | Blind checks for a run, with job states, audio IDs and saved preferences |
| `POST /training/{id}/checks` | Queue both takes atomically. Supply a validation sample ID and two candidates with run ID, step and optional style. Reference modes are `none`, `audio`, and `continuation`. The latter two need a separate training sample ID and consent. |
| `POST /listening-checks/{id}/vote` | Save A, B or tie once both jobs succeed and reveal the settings |
| `POST /productions` with `automatic: true` | Create the production and queue render followed by M4B export atomically. Optionally set `remember_series_voice` with a trained voice to reuse it for later books in the series. |
| `GET`, `PUT /training/{id}/guidance/{checkpoint_step}/{inference_steps}` | Read or set official-runtime plain narration guidance for this checkpoint. Send `{"guidance":1.5}` to set it or `{"guidance":null}` to use the application default. |
| `GET /health` | Liveness and version; no authentication |
| `POST /session` `{token}` | Exchange the API token for a session cookie |
| `GET /dashboard` | Counts, recent jobs, model and provider status |
| `GET /system` | Host, tools, data and model directories |
| `GET /gpus` | NVML snapshot |
| `GET /jobs?limit=` | Recent jobs |
| `GET /jobs/{id}` | Job and its state history |
| `POST /jobs/{id}/cancel` | Cancel a queued, running, failed or interrupted job |
| `POST /jobs/{id}/retry` | Requeue a failed, cancelled or interrupted job; resumes a paused one |
| `POST /jobs/{id}/pause` | Ask a running job to stop at its next safe point (audiobook generation only; 409 otherwise) |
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
| `POST /productions/{id}/render`, `POST /productions/{id}/export` `{format}` | Generate missing passages; export `m4b`, `mp3` or `flac` (202). A paused or interrupted render is resumed as the same job, so an export waiting on it still runs. |
| `POST /productions/{id}/pause` | Finish the passage in progress, then stop and free GPU memory (202) |
| `POST /productions/{id}/cast-revision` | `{book_id, title?}`. Prepare a separate edition with the current cast and reuse matching narration (201). |
| `POST /productions/{id}/voices` | Generate preview clips (202) |
| `POST /productions/{id}/voices/{key}/redo` | Choose a new take and mark that speaker's passages for regeneration |
| `GET /productions/{id}/voices/{key}/audio` | Play the current preview WAV, with range requests |
| `GET /productions/{id}/segments?status=&offset=&limit=` | Passages |
| `PATCH /productions/{id}/segments/{segment}` `{text?}`, `GET .../audio` | Redo a passage, generate it straight away and export the book again afterwards; its audio. The book's wording is kept in `original_text` while the text differs. |
| `POST /productions/{id}/segments/{segment}/keep` | Accept a flagged passage as it sounds (`review_note: "kept"`) |
| `GET /productions/{id}/review` | Flagged passages worst first, spoken text marked against what was heard (`parts`), optional per-passage `quality_issue` with a message and nullable earlier `sample_id`, the number of older passes eligible for regeneration (`outdated_readings`), the book's names with an example passage, and the respellings |
| `POST /productions/{id}/fix` | Recheck flagged passages with the book's names, retry failures, then export again (202). Optional `?include_outdated=true` also regenerates older passes whose transcripts conflict with the current reading rules. |
| `PUT /productions/{id}/pronunciations` `{pronunciations: [{written, spoken}]}` | Replace the book's respellings and regenerate every passage whose wording they change; returns `{redone}` |
| `GET /productions/{id}/word-checks`, `POST` `{word, retake_rounds?}` | Words being checked by ear, with passages, unheard and wrong counts; start listening for a word in every passage that says it, with `retake_rounds` (0-30) of new takes for those that sound wrong (202, a render job; exported again afterwards when rounds > 0) |
| `GET /productions/{id}/word-checks/{word}`, `PUT` `{accepted}`, `DELETE` | One word: readings grouped with counts, each passage with its occurrences (heard spelling, `start_secs`, `end_secs`), `verdict` and `right`; replace the accepted readings; stop checking it |
| `PUT /productions/{id}/word-checks/{word}/passages/{segment}` `{takes_asked, verdict}` | Mark the heard take `right` or `wrong`, or `null` to go by its reading (204) |
| `GET /productions/{id}/narrator-says?word=` | Up to six dataset samples in which the production's narrator says the word, best aligned first, each with where the word is in the sample's audio (`occurrence`, or null). Other narrators' datasets are used only when none of this narrator's has it |
| `GET /productions/{id}/files/{format}/{name}` | Download an exported file |
| `GET /training`, `POST /training` `{dataset_id, name, config?}` | Runs, availability and default settings; start a run (202). Needs the narrator's recorded consent |
| `GET /training/{id}`, `DELETE /training/{id}` | Run, job, checkpoints and loss curves; delete with its files |
| `POST /training/{id}/resume` | Continue from the last checkpoint (202) |
| `GET /datasets`, `POST /datasets` `{name, recording_ids, text_source?, min_secs?, max_secs?, min_confidence?, narration_only?}` | List or queue a build. `narration_only` holds quoted ebook passages out of training. |
| `GET /datasets/{id}`, `DELETE /datasets/{id}` | One dataset; delete it and its export |
| `GET /datasets/{id}/samples?filter=&offset=&limit=&order=` | `all`, `included`, `excluded`, `train` or `validation`. Split filters return included samples. `order=confidence` lists the least confident first |
| `PATCH /samples/{id}` `{included?, corrected?, start_secs?, end_secs?}` | Review; empty `corrected` clears it. A new cut needs both times (0.3–60 s long), refuses while the dataset exports, recomputes the heard text and marks the dataset as needing export again |
| `GET /samples/{id}/audio?pad=` | The clip as FLAC, cut on demand; `pad` (up to 10 s) adds recording either side |
| `GET /samples/{id}/alignment?pad=` | The sample, the padded window it sits in, and the transcript's timed words in that window, each marked as inside the cut or not |
| `POST /datasets/{id}/export` | Queue an export (202) |
| `DELETE /library/books/{id}` | Remove from the library; the original stays |

A production with a reference sample normally uses its corrected transcript for continuation.
Set `audio_only_reference: true` on `POST /productions` to condition on the sample audio alone.
Both modes require `reference_sample_id` and speaker consent. The production saves the
reference with the selected mode for subsequent renders and retakes.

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

## Narrators

| Route | Purpose |
|---|---|
| `GET /narrators` | Every narrator with a profile or named by a recording, dataset or training run, with counts and the consent in force. `profile` is null for a name without a profile |
| `POST /narrators` `{name, notes?}` | Create a profile (201). A name that differs only in case is refused |
| `GET /narrators/{id}` | Profile, consent in force, consent history, and the recordings, datasets, trained voices (with the series that read with them) and credited productions under that name |
| `PATCH /narrators/{id}` `{notes}` | Voice and style notes |
| `DELETE /narrators/{id}` | Only while no consent was ever recorded |
| `POST /narrators/{id}/consent` `{granted_by, granted_on, scope, evidence}` | Record consent to voice adaptation (201). `granted_on` is `YYYY-MM-DD`, not in the future; every field is required |
| `POST /narrators/{id}/consent/withdraw` | Stamp the consent in force as withdrawn; the record stays |

`POST /training` and `POST /training/{id}/resume` answer 422 until the dataset's narrator has
a profile with consent in force.

## Series and characters

| Route | Purpose |
|---|---|
| `GET /llm` | The configured language model server, whether it answers, and its models |
| `GET, POST /series`, `DELETE /series/{id}` | Series |
| `PUT /series/{id}/acronyms` | Replace series readings with `{"acronyms":[{"written":"PP","spoken":"Path Points"},{"written":"???","spoken":"unknown"}]}`. The optional `???` rule reads runs of three or more question marks after numeric counters are expanded. An empty list clears the rules. `GET /series` includes the saved rules. |
| `PUT /library/books/{id}/series` | `{series_id, number}` |
| `GET, POST /series/{id}/characters` | The cast |
| `PATCH, DELETE /characters/{id}` | `{name, aliases, description, voice_description}` |
| `PUT, DELETE /characters/{id}/reference` | Set the default dataset clip with `{sample_id, consent: true}` or clear the character's saved clips. The recording's linked ebook must belong to the character's series. |
| `POST /series/{id}/character-references` | `{book_id, dataset_ids, consent: true}`. Find missing reference clips by delivery in earlier ebook-aligned recordings. Returns `references_added`, new speakers in `added`, and coverage counts. `GET /series/{id}/characters` includes alternate sample IDs in `reference_variants`, keyed by delivery. |
| `POST /characters/{id}/merge` | `{into}` |
| `POST /library/books/{id}/analyze` | `{restart, chapters?}`; queues a `character_analysis` job for the ebook or selected chapter positions |
| `GET /library/books/{id}/quotes` | `chapter`, `unknown`, `offset`, `limit`; with text around each |
| `PATCH /quotes/{id}` | `{character_id}`, null for unknown |

Settings gained `llm_url`, `llm_model` and `llm_allow_remote`, then `gpu_target`: `auto` (a
connected GPU node, otherwise this computer), `local`, or a GPU node's name.

## GPU nodes

| Route | Purpose |
|---|---|
| `GET /nodes` | `{nodes, using, version}`: each node with `connected`, `version`, `gpu` (`name`, `total_mib`, `free_mib`), `workers` (`kind`, `problem`), `sessions` and `last_seen_at`; `using` names the node GPU work goes to, or is null |
| `POST /nodes` `{name}` | Add a computer (201): `{node, token}`. The token is shown only here; 422 if the name is taken, ignoring case |
| `DELETE /nodes/{id}` | Forget it and close its link; its token stops working |

A node itself uses these, with `Authorization: Bearer <node token>` instead of the API token
([protocol](../../contracts/worker-protocol.md#gpu-nodes)):

| Route | Purpose |
|---|---|
| `GET /node/connect` | WebSocket link |
| `GET /node/files/{sha256}` | An input file offered to one of its requests |
| `PUT /node/sessions/{session}/outputs/{param}[/{relative}]` | An output file of its current request; no size limit |

## Events

Each message is JSON with a `type`: `job` (the full job), `worker_log`, or
`generation_created`. A named `resync` event means the client missed messages and should
reload.

There is no API versioning yet; the web UI ships with the server.
