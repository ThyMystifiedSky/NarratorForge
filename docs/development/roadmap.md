# Roadmap

| Phase | Scope | State |
|---|---|---|
| 0 | Environment, research, decisions, repository | Done |
| 1 | Rust core, API, database, GPU monitoring, workers, scheduler, web UI | Done except the Tauri shell |
| 2 | VoxCPM2 integration | Both engines working and compared; short stability sessions passed |
| 3 | Ingestion and dataset preparation | Transcript-only path run on a real audiobook; ebook alignment needs a real ebook; noise handling |
| 4 | LoRA training | Training, resume and trained voices work; no long run evaluated yet |
| 5 | Character intelligence | Not started |
| 6 | Audiobook production and export | Chaptered production and export work on a test book; no full book yet |
| 7 | Desktop, Docker, Unraid, remote workers, optimization | Not started |

## Next, in order

1. Run ebook alignment on a real audiobook and ebook, and fix what it shows.
2. A first 1,000-step run, then listening comparisons of checkpoints, on long passages.
3. Listen to both engines and choose the production default.
4. Detect music, noise and clipping in samples.
5. Batched requests for Nano-vLLM, with an accuracy check under batching.
6. Produce a whole book; add pronunciation, continuity and quality checks.
7. Series, narrator and character profiles.
