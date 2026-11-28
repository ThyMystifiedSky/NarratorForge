# Changelog

Format: [Keep a Changelog](https://keepachangelog.com/). No releases yet.

## [Unreleased]

### Added
- Book series, character profiles and dialogue attribution by a local or OpenAI-compatible
  language model, with corrections that later analysis keeps.

### Fixed
- Datasets: words Whisper reports twice are merged, and a pause swallowed by a sentence's first
  word is found, so more samples are kept with cleaner edges.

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
