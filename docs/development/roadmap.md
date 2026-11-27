# Roadmap

| Phase | Scope | State |
|---|---|---|
| 0 | Environment, research, decisions, repository | Done |
| 1 | Rust core, API, database, GPU monitoring, workers, scheduler, web UI | Done except the Tauri shell |
| 2 | VoxCPM2 integration | Native runtime working; Nano-vLLM, comparison and stability testing open |
| 3 | Ingestion and dataset preparation | Not started |
| 4 | LoRA training | Not started |
| 5 | Character intelligence | Not started |
| 6 | Audiobook production and export | Not started |
| 7 | Desktop, Docker, Unraid, remote workers, optimization | Not started |

## Next, in order

1. Run a few hundred requests for stability; profile why GPU utilization stays near 40%.
2. Decide how to run Nano-vLLM ([ADR 0005](../decisions/0005-native-windows-first.md)), then
   add it and compare.
3. Install FFmpeg; implement audio import with metadata, chapters and hashing.
4. Add a transcription environment (verify CTranslate2 on Blackwell) and alignment to EPUB.
5. Datasets with versioning and a review editor.
6. A 10 to 50 step LoRA smoke test, with approval.
