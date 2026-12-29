# 0008: A desktop shell over the same server, and GPU nodes that dial in

Supersedes [0006](0006-desktop-later.md), which deferred the desktop app.

**Status.** Built. The desktop shell, and GPU nodes as described here: `narratorforge node`,
the desktop app's **Lend this GPU**, and the server side. The Docker image for a headless hub
is written but has not been built.

**Context.** The owner wants three ways to run NarratorForge:

1. A program to open on the gaming PC, without a browser or a console window.
2. A headless server, for example on an Unraid box that holds the library but has no
   suitable GPU.
3. That server using the gaming PC's GPU. The desktop app on the PC should be able to
   lend its GPU to the server.

The brief asks for Tauri 2, one frontend and application core shared by every form, and
remote GPU workers (§3, §5, §6).

## Desktop

**Decision.** `apps/desktop` is a Tauri 2 shell (`nf-desktop`). It contains no application
logic and does one of three things:

- **This computer, nothing running:** it starts `nf_server::App` and `nf_server::serve` in its
  own process, exactly as `narratorforge serve` does, and shows the web UI.
- **This computer, a server already running** (`Start NarratorForge.cmd`): it shows that
  server. That server holds the data folder lock, so a second one could not start anyway.
- **A server elsewhere:** it shows that server's web UI. The server's own sign-in handles
  its API token.

Closing the window while jobs are queued or running hides it in the notification area.
Running work keeps going. Quitting asks first, then stops the server the way Ctrl+C does.
The web UI gets exactly one native call, a folder dialog, and only when it comes from
`127.0.0.1` or `localhost`. A remote server's page gets no access to the shell.

**Why not a native Rust GUI.** It would duplicate every screen, which the brief forbids, and
lose the browser and headless forms.

**Why Tauri 2 rather than 3.** Tauri 3 is in alpha. Tauri 2 uses the system WebView2 on
Windows, so the shell adds about 10 MB rather than a bundled browser.

## GPU nodes

**Decision.** A GPU node is NarratorForge running on a machine with a GPU, in node mode.
The machine that holds the library and the database is the **hub**.

- **The node dials out.** It connects to the hub over a WebSocket and authenticates with a
  node token made on the hub. The gaming PC opens no port. The hub needs only the port it
  already serves the web UI on.
- **The node runs the same Python workers** in its own environments, with its own copy of
  the pinned, verified models (ADR 0003). Weights are never sent over the network.
- **Placement happens at the worker level.** Every model call already goes through one
  worker slot, which starts a worker process, loads it and sends it requests. The slot gains
  a remote kind that relays the same protocol messages to a node. Job handlers do not change:
  speech, transcription, production and training each work on a node.
- **Files move by declared role.** The protocol passes file paths, never data. For each
  method, the contract lists which parameters are input files or folders, output files or
  folders, or models. The hub registers inputs by SHA-256. The node fetches the ones it
  lacks over HTTP into a content-addressed cache and rewrites the paths. After a request
  ends, the node uploads its outputs, and the hub writes them where the job asked. Large
  inputs, such as a recording or a dataset, cross the network once per content.
- **Free memory comes from the node.** The node reports free VRAM every few seconds, and
  the scheduler's existing VRAM gate reads the GPU that will do the work. A game on the PC
  that takes the memory makes jobs wait, as they do locally now.
- **One GPU job at a time, as now.** A runtime setting chooses where GPU work runs:
  automatically (a connected node first, otherwise this computer), on this computer only,
  or on one named node.

**Security.**
- Node tokens are separate from the API token, stored only as hashes, and can be revoked.
- A node token opens only the node endpoints. A node can download only the files
  registered for its own requests.
- Nothing is encrypted without TLS. Over plain HTTP the traffic is readable on the local
  network, so the docs say to use a trusted LAN or a TLS proxy, as for the web UI.

**Consequences.**
- A node needs the same setup as a standalone install: uv environments, the trainer and the
  models. A hub with no GPU needs none of them.
- The first use of a recording or dataset on a node copies it over the network.
- A node that disconnects mid-request fails that request. Retry rules apply as for a
  crashed worker: synthesis retries once, training resumes from the last checkpoint that
  reached the hub.
- Splitting one job across several GPUs, and running jobs on two GPUs at once, are not
  part of this decision.
