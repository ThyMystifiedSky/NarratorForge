# Roadmap

| Phase | Scope | State |
|---|---|---|
| 0 | Environment, research, decisions, repository | Done |
| 1 | Rust core, API, database, GPU monitoring, workers, scheduler, web UI | Done except the Tauri shell |
| 2 | VoxCPM2 integration | Both engines working and compared; short stability sessions passed |
| 3 | Ingestion and dataset preparation | Transcription engine in place (used for checks); ingestion not started |
| 4 | LoRA training | Not started |
| 5 | Character intelligence | Not started |
| 6 | Audiobook production and export | Word check and bounded regeneration done; the rest not started |
| 7 | Desktop, Docker, Unraid, remote workers, optimization | Not started |

## Next, in order

1. Listen to both engines and choose the production default.
2. Batched requests for Nano-vLLM, with an accuracy check under batching.
3. Install FFmpeg; implement audio import with metadata, chapters and hashing.
4. Transcribe imported recordings and align them to EPUB text.
5. Datasets with versioning and a review editor.
6. A 10 to 50 step LoRA smoke test, with approval.
