# Roadmap

| Phase | Scope | State |
|---|---|---|
| 0 | Environment, research, decisions, repository | Done |
| 1 | Rust core, API, database, GPU monitoring, workers, scheduler, web UI | Done except the Tauri shell |
| 2 | VoxCPM2 integration | Both engines working and compared; short stability sessions passed |
| 3 | Ingestion and dataset preparation | Transcript-only path run on a real audiobook; ebook alignment needs a real ebook; noise handling |
| 4 | LoRA training | Not started |
| 5 | Character intelligence | Not started |
| 6 | Audiobook production and export | Word check and bounded regeneration done; the rest not started |
| 7 | Desktop, Docker, Unraid, remote workers, optimization | Not started |

## Next, in order

1. Run ebook alignment on a real audiobook and ebook, and fix what it shows.
2. A 10 to 50 step LoRA smoke test with the official trainer, which will also confirm the
   export format.
3. Listen to both engines and choose the production default.
4. Detect music, noise and clipping in samples.
5. Batched requests for Nano-vLLM, with an accuracy check under batching.
6. Series, narrator and character profiles.
