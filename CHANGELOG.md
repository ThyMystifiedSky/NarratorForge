# Changelog

Format: [Keep a Changelog](https://keepachangelog.com/). No releases yet.

## [Unreleased]

### Added
- GPU nodes: a NarratorForge server without a suitable GPU, such as one on an Unraid box, can
  run speech, transcription and voice training on another computer's GPU. Add the computer
  on the Hardware page, then run `narratorforge node --hub <address>` there, or choose
  **Lend this GPU** in its desktop app. The node connects to the server, fetches what it
  needs by content hash, and sends results and training checkpoints back. Settings choose
  where GPU work runs: a connected node, this computer, or one named node.
- Dockerfile and compose file for a headless server, not yet built. The container runs as
  PUID and PGID (Unraid's 99 and 100 by default), and makes an API token on first start if
  none is set.
- Unraid Community Applications template (`templates/narratorforge.xml`, `ca_profile.xml`)
  and a workflow that publishes the image to `ghcr.io/thymystifiedsky/narratorforge` for
  version tags.
- Desktop app (`Start NarratorForge Desktop.cmd`): NarratorForge in its own window, running
  inside it, showing the one already running, or showing a server elsewhere. Work keeps
  going in the notification area when the window closes. It has notifications for finished
  jobs and the system folder dialog for library folders.
- Narrators page: every narrator the library credits, with a profile for voice and style
  notes, the recordings, datasets, trained voices and productions under that name, and a
  consent record (who, when, what it covers, where it is kept) with its history. Training a
  voice is refused until its narrator's consent is recorded, and stops being allowed when it
  is withdrawn.
- Alignment editor: a training sample's waveform with the recording around it and the
  transcript's words beneath, least confident samples first. Drag, resize, nudge or snap the
  cut to the words, hear the cut, the context or a single word, and save from the keyboard.
- Quality review page: flagged passages worst first, with missing, misheard and added words
  marked in the text; keyboard listening (keep, new take, edit, hear the passage before);
  **Fix automatically**, which hears every flagged passage again knowing the book's names and
  retakes the rest; a list of the book's names with a passage to hear each in and
  respellings that regenerate every passage using them. Changes are generated and the book
  exported again without further clicks.
- Production: the voice is given speakable text (respellings, shortened sound effects,
  stat-list symbols read as pauses), and the word check is told the passage's names.
- Production: Pause finishes the passage in progress, frees the GPU and stops; Resume
  continues where it stopped, and the automatic export still runs at the end. Pausing loses
  no generated audio.
- Book series, character profiles and dialogue attribution by a local or OpenAI-compatible
  language model, with corrections that later analysis keeps.
- Production: designed voices for the narrator and described characters, with previews to
  hear before generating and another take on request.
- The project brief and a staged progress checklist in `docs/`.

### Fixed
- Library page: a large library no longer hangs the browser. Each audiobook's ebook list is
  built only while it is in use, and audiobooks and ebooks show 50 to a page, with a filter.
- Word check: a name the recognizer splits in two ("storm warden") no longer counts as two
  errors.
- Datasets: words Whisper reports twice are merged, and a pause swallowed by a sentence's first
  word is found, so more samples are kept with cleaner edges.
- Datasets: a misheard first or last word (often an invented name) now stays in its sentence
  and its clip instead of being reported as unspoken and cut off.
- Datasets: a second export of the same dataset no longer runs beside the first and damages it;
  a dataset cannot be deleted, re-exported or trained from while its folder is in use; deleting
  it also removes a part-written export.
- Models: asking twice for a download or verification queues it once.
- Training: a larger batch no longer silently drops the longer clips.

### Changed
- `narratorforge serve` and `narratorforge node` stop as cleanly on SIGTERM, which
  `docker stop` sends, as on Ctrl+C.
- Training defaults to a batch of 4 and keeps PyTorch within the free memory: 1.8 times as fast
  per step. It measures every 250 steps instead of 100, and dataset export cuts several
  clips at once.
- Recordings are transcribed in batches, about 5 times as fast.
- Word check: numbers match whether written as words or digits, so correct takes are not redone.

### Added
- Rust workspace: core, database, hardware, workers, models, scheduler, providers, server, CLI.
- SQLite (WAL) storage with migrations and a persistent job scheduler.
- Versioned worker protocol over stdio with process-tree supervision.
- VoxCPM2 native inference with a pinned, checksum-verified model.
- REST API, server-sent events, token authentication for network access.
- React web UI: dashboard, speech lab, model manager, jobs, hardware, settings.
- `doctor`, `models`, `synth`, `bench` and `serve` commands.
- Nano-vLLM engine on native Windows, with `flash-attn` compiled from source, selectable per
  request.
- Benchmarks for batching, LoRA format compatibility and transcription accuracy.
- Audiobook and ebook import with a library page, restricted to configured folders.
- Resumable transcription, ebook alignment, reviewable training datasets and FLAC export.
- Datasets belong to a narrator and are stored under that name; narrator and author can be
  corrected; `library list` and `library set` commands.
- Optional transcript-only datasets for narration without an ebook.
- Library folders can be added in the app on a local server; batch import, bulk narrator,
  ebook match suggestions, transcribe-all and a next step shown for each audiobook.
- `Start NarratorForge.cmd` launcher and `serve --open`.
- Production studio: ebooks become audiobooks passage by passage, with review, retakes and
  chaptered M4B, MP3 and FLAC export labelled as synthetic.
- LoRA training with the official trainer: durable runs stored per narrator, stop and resume,
  loss charts in the Training studio, and speaking with any checkpoint in either engine.
- Fixed: a partly transcribed audiobook was shown as transcribed with no way to continue, and
  the same transcription could be queued twice.
- Generated speech is checked by transcription and regenerated, within a limit, when words
  were added or lost.
