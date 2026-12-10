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
| `crates/node` | GPU node: lends this computer's GPU to a server elsewhere |
| `crates/cli` | `narratorforge` binary |
| `apps/web` | React UI |
| `apps/desktop` | Tauri 2 desktop shell (`nf-desktop`) |
| `workers/common` | Python side of the protocol (standard library only) |
| `workers/voxcpm` | VoxCPM2 environment and engine |
| `contracts` | Protocol specification and shared fixtures |

## Rules

- Rust owns persistent state. Workers never open the database.
- Each AI engine gets its own uv environment.
- `nf-core` has no HTTP, database or UI dependencies; nothing depends on Tauri.
- Large artifacts are files; the database stores relative paths.

## Desktop and headless

`nf_server::App` is the whole application and `nf_server::serve` exposes it. Two programs
use them:

- `narratorforge serve` (`crates/cli`): headless, for a browser, a server or a container.
- `narratorforge-desktop` (`apps/desktop`): a Tauri 2 window. It runs the same two calls in
  its own process, shows a NarratorForge already running on this computer, or shows one
  elsewhere.

The shell adds a window, a notification-area icon, notifications and a native folder dialog,
and no application logic ([ADR 0008](../decisions/0008-desktop-shell-and-gpu-nodes.md)).

## GPU nodes

A server without a suitable GPU, such as one in a Docker container, can run its model
workers on another computer. That computer runs `narratorforge node` or the desktop app's
**Lend this GPU**, which dials the server (`crates/node`). Providers start workers through a
`Launcher` (`crates/workers/src/launch.rs`); the server's launcher (`crates/server/src/nodes.rs`)
starts them here or opens a session on the node, and relays the worker protocol
([GPU nodes](../../contracts/worker-protocol.md#gpu-nodes)). Job handlers do not know
where their worker runs.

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
