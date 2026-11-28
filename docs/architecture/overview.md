# Architecture overview

```
 React UI ──HTTP/SSE──┐
 CLI ─────────────────┤
                      ▼
              nf-server (application core + Axum API)
               │        │            │
        nf-scheduler  nf-models   nf-providers ──nf-workers──▶ Python worker ──▶ GPU
               │                                   (stdio, NDJSON)
          nf-database ──▶ SQLite        nf-hardware ──▶ NVML
                          files: artifacts/, models/
```

## Components

| Path | Responsibility |
|---|---|
| `crates/audio` | FFmpeg and FFprobe: inspection and decoding |
| `crates/books` | EPUB and text parsing |
| `crates/characters` | Quote finding, attribution prompts and the cast (pure functions) |
| `crates/core` | Domain types, job state machine, configuration, events |
| `crates/datasets` | Alignment, sentence timing, sample cutting (pure functions) |
| `crates/database` | SQLx, migrations, jobs, settings, generations |
| `crates/hardware` | NVML, host and tool discovery |
| `crates/workers` | Protocol types and process supervision |
| `crates/models` | Pinned manifests, cache discovery, verified download |
| `crates/scheduler` | Durable job dispatch, GPU slot, VRAM gating |
| `crates/providers` | Provider traits and the VoxCPM2 native provider |
| `crates/server` | `App` (the application core), job handlers, API, security |
| `crates/cli` | `narratorforge` binary |
| `apps/web` | React UI |
| `workers/common` | Python side of the protocol (standard library only) |
| `workers/voxcpm` | VoxCPM2 environment and engine |
| `contracts` | Protocol specification and shared fixtures |

## Rules

- Rust owns persistent state. Workers never open the database.
- Each AI engine gets its own uv environment.
- `nf-core` has no HTTP, database or UI dependencies; nothing depends on Tauri.
- Large artifacts are files; the database stores relative paths.

## Desktop and headless

`nf_server::App` is the whole application and `nf_server::serve` exposes it. The CLI uses
both. A Tauri shell can embed the same two calls, or point at a remote server. **No Tauri
application exists yet** ([ADR 0006](../decisions/0006-desktop-later.md)).

## Data directory

```
<data>/narratorforge.db   narratorforge.lock   config.toml (optional)
<data>/artifacts/audio/<generation id>.wav
<data>/library/<item id>/...      copies, only when requested
<data>/models/<org--repo>/<revision>/...
```

One process may use a data directory at a time, enforced by the lock file.

## Related

[API](api.md) · [library](library.md) · [datasets](datasets.md) · [training](training.md) · [production](production.md) · [characters](characters.md) · [jobs and GPU](jobs-and-gpu.md) · [providers and models](providers.md) ·
[data model](data-model.md) · [security](security.md) · [project plan](../development/roadmap.md) ·
[worker protocol](../../contracts/worker-protocol.md)
