# Architecture decision records

| # | Decision | Status |
|---|---|---|
| [0001](0001-rust-core-python-workers.md) | Rust owns the application; Python runs models | Accepted |
| [0002](0002-stdio-json-protocol.md) | Newline-delimited JSON over stdio | Accepted |
| [0003](0003-pinned-verified-models.md) | Pinned, checksum-verified model storage | Accepted |
| [0004](0004-durable-scheduler.md) | SQLite-backed scheduler, no automatic re-runs | Accepted |
| [0005](0005-native-windows-first.md) | Native Windows, Nano-vLLM built from source | Accepted |
| [0006](0006-desktop-later.md) | Embeddable core now, Tauri shell later | Superseded by 0008 |
| [0007](0007-check-speech-by-transcription.md) | Check generated speech by transcription | Accepted |
| [0008](0008-desktop-shell-and-gpu-nodes.md) | A desktop shell over the same server, and GPU nodes that dial in | Accepted |

Each decision lives in one place. Change it by adding a record that supersedes it.
