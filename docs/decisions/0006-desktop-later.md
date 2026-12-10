# 0006: Embeddable core now, Tauri shell later

**Superseded** by [0008](0008-desktop-shell-and-gpu-nodes.md).

**Decision.** Keep the application in a library (`nf_server::App` plus `serve`) with no UI
framework dependency. Build the Tauri 2 shell after the speech and ingestion foundations.

**Why.** The first priority was proving generation on the GPU. The shell adds packaging work
without reducing technical risk.

**Consequences.** No desktop build yet. Tauri compatibility is by design only and **not
verified**. Tauri 3 is in alpha at the time of writing; the plan remains Tauri 2.
