# Project plan

Every requirement of [the project brief](../project-brief.md) (the owner's original
instructions, kept word for word) as a checklist. This file is the only record of progress
against it. Section numbers (§) point into the brief.

**How to tick:** `[x]` means built **and** verified by a test or a real run. Anything built but
not verified, or only partly built, stays `[ ]` with a note starting "Partial:". Caveats belong
in [known limitations](limitations.md).

**The project is not finished.** The core path (import, dataset, training, speech, chaptered
export) works. Large parts of the brief are not built, and no voice or book has yet been judged
good by a listener.

## The owner's goal and how it will be tested

Train on the narrator's existing audiobooks of this series (books 1–14, each with its
ebook), then produce books that have no audiobook. To learn how good that will be, a
whole book is regenerated from its ebook and compared with the real narration.

**The compared book must not be in the training data**, or the comparison flatters the model:
a new book will never have been heard in training. So:

1. Prepare books 1–14 (transcribe, align with their ebooks).
2. Train on books 1–13, holding out book 14.
3. Regenerate book 14 and compare it with the original.
4. When the result is acceptable, retrain on books 1–14 before producing new books.

## Next, in order

Books 1-14 are imported, transcribed and aligned. A narration-only voice trained for 6,000
steps on books 1-13; see [Books 1-13 against Book 14](benchmarking.md#books-1-13-against-book-14).

In blind listening, the Book 14 voice (step 750) beat books 1-13 step 4000 on all eight Book 14
passages. That panel favoured it with a home advantage.

1. Produce Book 15 with the Book 14 voice. Run `benchmarks/new_words.py` on the ebook, then
   generate and review one complete pilot chapter before the rest. Listen to its new names
   first; build a pronunciation dictionary for the names the voice gets wrong.
2. Run a fair test of recency against breadth: compare a Book 13-only voice with the books 1-13
   voice on Book 14. A books 1-14 production run waits for that test.
3. Generate several complete chapters and compare them with the original at chapter length.
   A whole-book regeneration remains the final test.
4. Repeat the panels with `--dialogue` passages.
5. Dialogue: compare a mixed dataset with the narration-only export at matched hours, and try
   clean references from the same character in another chapter.
6. Choose the production engine by ear; add batched generation to Nano-vLLM.
7. Use the quality review, alignment editor and narrator profiles on real books and
   datasets, then the desktop app and Docker.
8. Run a hub on the Unraid box with the gaming PC as its GPU node, across the real network.

## Phase 0: environment, research, repository (§3, §25, §28, §29)

- [x] Inspect the environment, GPU compatibility and tools ([report](environment-report.md))
- [x] Research the referenced projects ([notes](../research/speech-engines.md))
- [x] Architecture documents and decision records
- [x] Git repository, README, contributing, security, changelog, agent guides
- [x] `.gitignore`, `.gitattributes`, `.editorconfig`, example configuration
- [x] Pull request and issue templates, dependency update configuration
- [x] Dependency and model license inventories
- [ ] GitHub Actions CI (Partial: written, never executed)

## Phase 1: application foundation (§4–6, §9, §20, §21, §23)

### Core, API and storage
- [x] Cargo workspace; Rust owns all persistent state
- [x] Axum REST API, server-sent events, typed errors, command line
- [x] SQLite in WAL mode with migrations; persistent settings
- [ ] Apache Arrow and Parquet manifests (only if size justifies them)

### Workers
- [x] Versioned, typed protocol over stdio with shared fixtures
- [x] Progress, heartbeats, cancellation, timeouts, process-tree cleanup, restart
- [x] Separate uv environments with lockfiles
- [x] Authenticated network protocol for remote workers (GPU nodes over a WebSocket, with
      revocable node tokens and files moved by content hash)

### Provider interfaces (§9)
- [x] Speech synthesis, reference conditioning, voice design, capability discovery
- [x] Transcription, LoRA loading, training, model download
- [ ] Streaming synthesis
- [ ] Forced alignment, speaker embedding and acoustic analysis (Partial: traits declared,
      nothing implements them)

### Jobs
- [x] Durable states, dependencies, priorities, retries, history, crash recovery
- [x] Cancellation; no automatic re-run of interrupted jobs
- [ ] Pause and resume (Partial: audiobook generation pauses after the current passage and resumes in place; training stops and resumes from its last checkpoint; other jobs can only be cancelled)

### GPU resources (§20)
- [x] NVML discovery: utilization, memory, temperature, power
- [x] One GPU job at a time, VRAM check before start, idle unload, out-of-memory retry
- [x] Never terminates processes it did not start
- [ ] Configurable per-model memory budgets (Partial: safety margin only)
- [ ] Concurrent inference, multiple GPUs

### Security and privacy (§23)
- [x] Localhost by default; token required for network access
- [x] Restricted filesystem access, input validation, no shell execution
- [x] Pinned, checksummed models; no remote model code
- [x] Book text leaves the machine only after an explicit opt-in
- [ ] Encrypted credential storage (Partial: environment variable only)
- [ ] Session expiry and TLS

## Phase 2: VoxCPM2 speech (§7, §8, §26)

- [x] VoxCPM2 2B, unquantized, 48 kHz; pinned download with cache reuse
- [x] Official runtime: voice design, reference conditioning
- [x] Nano-vLLM engine, benchmarked against the official runtime
- [x] LoRA loading in both engines
- [x] Reproducible load, memory and single-request benchmarks
- [x] Short stability sessions
- [ ] Hour-scale stability
- [ ] Batched generation (Partial: benchmarked, not used by the application)
- [ ] Streaming
- [ ] Long single requests
- [ ] Acceleration study: FlashAttention, SDPA, torch.compile, CUDA graphs
- [ ] Engine choice by listening (Partial: official preferred for a trained voice)
- [ ] voxcpm-rs evaluation (Partial: researched only)
- [ ] Qwen3-TTS, vLLM-Omni providers

## Phase 3: ingestion and datasets (§11–13)

### Import
- [x] MP3, M4B, M4A, WAV, FLAC, AAC; single files or folders
- [x] EPUB and TXT; chapters, metadata, duration, streams
- [x] Hashing, duplicate detection, progress, cancellation
- [x] Reference or copy originals; never modify them; refuse DRM
- [ ] VTT and SRT transcripts
- [ ] Cover art
- [ ] Series import in one step (Partial: books are imported one at a time or as a selection)
- [ ] Full decode check for corrupted audio

### Preparation
- [x] Faster-Whisper large-v3 transcription with word timestamps, resumable
- [x] Ebook alignment; differences recorded, never forced
- [x] Sentence-bounded samples cut at measured pauses, configurable lengths
- [x] Alignment confidence and held-back reasons
- [x] Manual review: listen, include or exclude, correct text
- [x] Lossless clips without filtering or level changes
- [x] Training and validation split by whole chapters
- [x] Run on a whole real book with its ebook (31.8 h)
- [ ] Separate test split
- [ ] Clipping, music and noise detection; audio quality scores
- [ ] Duplicate and near-duplicate sample detection
- [ ] Dialogue and narration labels on samples
- [ ] WhisperX or Montreal Forced Aligner evaluation
- [ ] Incremental dataset updates
- [ ] Per-sample metadata of §13: series, character, emotion, performance (Partial: source,
      times, texts, confidence, split and inclusion are stored)

## Phase 4: training (§15, §16)

- [x] Official VoxCPM2 LoRA training as a durable job, bf16
- [x] Rank, alpha, learning rate, batch, accumulation, steps, checkpoint interval
- [x] Metrics, loss charts, checkpoints, optimizer state, stop and resume
- [x] Training studio; dataset and model lineage per run
- [x] Speak with a chosen checkpoint
- [x] Smoke runs up to 40 steps
- [x] 1,000-step run (its voice not yet judged)
- [ ] Rank 64 comparison
- [x] Trained against untrained listening comparison (three short passages, one listener)
- [ ] Experiment comparison view (Partial: Training Studio compares two checkpoints, delivery instructions and optional references on a validation passage. It saves blind votes and measures pitch, pauses and duration. Multi-passage speaker similarity and word reports are still benchmark scripts.)
- [x] Training on several books (books 1-13, 188 h narration-only, 6,000 steps; not yet judged by ear)
- [ ] Data study: 1, 5, 20, 50, 100+ hours
- [ ] Early stopping and overfitting detection
- [ ] Gradient checkpointing and memory-efficient optimizers
- [ ] Full-parameter fine-tuning

## Phase 5: character intelligence (§10, §14)

- [x] Series with one shared cast
- [x] Any OpenAI-compatible language model; local by default
- [x] Dialogue attribution with validated structured replies
- [x] Names, aliases, descriptions; unknown speakers stay unknown
- [x] Corrections and merging; user choices are never overwritten
- [x] Designed character voices in production, with previews (not judged by ear)
- [ ] Splitting profiles
- [ ] Titles and relationships
- [ ] Emotion, scene, narrator or inner-monologue and performance analysis
- [ ] Pronunciation suggestions and dictionary (Partial: the book's names are found and
      listed for respelling, and a word can be checked by ear in every passage and retaken
      until it sounds right; nothing suggests a respelling)
- [x] Narrator profiles with recorded consent (notes, consent history, linked recordings,
      datasets, voices and productions; training refused without consent)
- [ ] Character reference recordings and dialogue samples from the audiobooks (Partial:
      the cast can use reviewed clips and search earlier books for matching named quotes;
      automatic coverage of untagged exchanges remains open)
- [ ] Accent, pacing and speaking-style profiles
- [ ] Acoustic embeddings, prosody analysis, voice clustering
- [ ] Compare reference, embedding, shared-adapter and per-character LoRA approaches
- [ ] BookNLP and Basalt evaluation (Partial: researched; Ollama is what was tested)

## Phase 6: production and quality (§17–19)

### Production
- [x] Chapters and passages from an ebook; persistent and resumable
- [x] Queue rendering and chaptered M4B export from a single Production action (verified with a short two-chapter EPUB on the official runtime)
- [x] Choose engine, trained voice, reference clip, characters
- [x] Word check against the text with bounded retakes, then manual review
- [x] Edit and regenerate single passages
- [x] Voice previews before generating
- [ ] Choose series, narrator profile, pronunciation dictionary and performance settings
      (Partial: respellings per book, inherited within a series)
- [ ] Continuity conditioning between passages
- [ ] Emotion and performance direction
- [ ] One whole real book produced

### Quality assurance
- [x] Missing, repeated and added words
- [ ] Word and character error rate in the application (Partial: benchmark script only)
- [ ] Speaker similarity, character consistency, pronunciation accuracy (Partial: speaker similarity measured for three held-out clips)
- [ ] Pacing, pauses, discontinuities, clipping, noise, loudness consistency
- [ ] Retry, failure and real-time-factor reporting per production
- [ ] Side-by-side listening comparisons
- [ ] Regenerate a book held out of training and compare it with its original narration
- [ ] Chapter-level listening evaluation

### Export
- [x] WAV passages; chaptered M4B, MP3 and FLAC
- [x] Chapter markers, title, author, narrator credit, synthetic-speech label
- [x] Loudness matching and pauses
- [ ] Series name and number, cover art, description, publication data
- [ ] Bitrate and quality settings; lossless whole-book master
- [ ] Checked in Audiobookshelf, Plex and mobile players

## User interface (§22)

- [x] Dark and light themes, persistent preferences, live job progress
- [x] Library, series, characters, datasets, training, models, production, jobs, hardware,
      settings, speech lab
- [ ] Dashboard (Partial: no recent projects or training experiments)
- [x] Narrators page
- [x] Alignment editor with waveform and movable cuts (drag, nudge, snap to words, least
      confident first; tested with synthetic audio, not yet used on a real dataset)
- [x] Quality review page (flagged passages worst first with marked differences, keyboard
      listening, automatic fix, names and respellings; tested with the test workers, not yet
      used on a real book)
- [ ] Production studio ebook import (Partial: import is on the library page)
- [x] Pronunciation corrections (per book, inherited within a series)
- [x] Check a word by ear: every passage that says it heard without hints, readings grouped,
      clips of just the word played in a row, marks, rounds of new takes, and the narrator's
      own reading from dataset samples (tested with the test workers; the grouping replayed
      on saved Book 15 transcripts)
- [ ] Audio comparison in the training studio
- [ ] Keyboard navigation and contrast review (Partial: automated axe checks only)

## Testing (§27)

- [x] `cargo fmt`, `clippy`, unit and integration tests
- [x] pytest, Ruff, mypy for the protocol package, protocol fixtures on both sides
- [x] ESLint, type check, Vitest component and accessibility tests
- [x] CPU tests separate from manual GPU checks
- [ ] Playwright browser tests
- [ ] Type checking of the engine workers
- [ ] Automated GPU smoke test

## Documentation (§29)

- [x] Vision, architecture, decisions, setup, security, testing, benchmarking, limitations
- [x] Getting started for users
- [ ] Linux and WSL2 setup (Partial: written or noted, never run)

## Phase 7: distribution and scale (§3, §5, §30)

- [x] Tauri 2 desktop app: native folder dialog, notifications, notification-area menu,
      window state, remote server (run on Windows; the remote-server path tested only
      against a local address)
- [ ] Windows and Linux desktop builds (Partial: Windows builds and runs; no installer; Linux
      never built)
- [ ] Linux compiled and run (Partial: Linux CI passed and container server started on
      Unraid; Linux GPU runtime not verified)
- [ ] WSL2 workers
- [ ] Docker Compose (Partial: image built and published by GitHub Actions; Compose setup
      not exercised)
- [ ] Unraid (Partial: Community Applications template, image workflow and guide written;
      published image started from the template; end-to-end GPU job and submission pending)
- [x] GPU nodes: a server uses another computer's GPU; the desktop app can lend its GPU
      (server and node tested on one computer over TCP, including real speech on the RTX 5090)
- [ ] Multi-GPU workers
- [ ] Inference throughput and training memory optimization (Partial: training is 1.8 times as
      fast per step; speech generation is unchanged)
