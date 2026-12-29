# NarratorForge

[![CI](https://github.com/ThyMystifiedSky/NarratorForge/actions/workflows/ci.yml/badge.svg)](https://github.com/ThyMystifiedSky/NarratorForge/actions/workflows/ci.yml)
[![Docker image](https://github.com/ThyMystifiedSky/NarratorForge/actions/workflows/docker.yml/badge.svg)](https://github.com/ThyMystifiedSky/NarratorForge/actions/workflows/docker.yml)
[![License GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

NarratorForge is a local-first audiobook studio. Build a training dataset from recordings you
have permission to use, train a narrator voice with recorded consent, and turn an EPUB into a
chaptered audiobook. Run it in a browser, in a Windows desktop window, or on a server such as
Unraid that can use your gaming PC's GPU.

[Getting started](docs/user/getting-started.md) · [Unraid and Docker](docs/user/unraid.md) ·
[Source setup](docs/development/setup.md) · [Discord](https://discord.gg/BsUgBu65YG) ·
[Report an issue](https://github.com/ThyMystifiedSky/NarratorForge/issues)

## What you can do

- **Build datasets** from one or more audiobooks. Transcribe recordings, align them to their
  ebooks, and review the clips in a waveform editor before exporting them.
- **Train a voice** with [VoxCPM2](https://github.com/OpenBMB/VoxCPM) LoRA fine-tuning.
  Compare checkpoints in level-matched blind listening tests and save a narrator voice for a series.
- **Produce an audiobook** with a trained, designed, or consented reference voice. Reuse a cast
  across a series, design character voices or condition them on consented clips from previous
  books, and pause a long render between passages. Training learns one narrator voice per dataset.
- **Review the audio** with optional Whisper large-v3 word checks and automatic retakes.
  Listen to flagged passages, keep or redo individual takes, and save respellings for later
  books in the series.
- **Export** one chaptered M4B, or individual chapters in MP3 or FLAC.

## Install

### Windows browser or desktop

Install the [source prerequisites](docs/development/setup.md#requirements), including
FFmpeg, Visual Studio C++ Build Tools, Rust, Node.js, uv, and Python. The GPU computer
needs an NVIDIA driver that supports CUDA 12.8 or newer. Budget about 8 GB for the two models,
plus space for worker environments, the library, checkpoints, and production audio.

```powershell
git clone https://github.com/ThyMystifiedSky/NarratorForge.git
cd NarratorForge
.\scripts\setup.ps1
```

Double-click **Start NarratorForge.cmd** to open the browser UI at <http://127.0.0.1:7878>,
or **Start NarratorForge Desktop.cmd** for a Tauri window that can also connect to an existing
server. In **Model manager**, download **VoxCPM2** and **Whisper large-v3**. The CLI is at
`target\release\narratorforge.exe`. Run `doctor` to check the installation or `serve` to
start the server from a terminal.

### Unraid or Docker

The [published container image](https://github.com/ThyMystifiedSky/NarratorForge/pkgs/container/narratorforge)
is `ghcr.io/thymystifiedsky/narratorforge:latest`. It hosts the library, database, jobs, and
web UI. A separate NarratorForge installation with an NVIDIA GPU runs the models.

1. Follow the [Unraid install guide](docs/user/unraid.md#install-from-the-unraid-template)
   to install from the XML template before the Community Apps listing is available.
   For Docker Compose, [build the server image from source](docs/user/unraid.md#docker-compose).
2. Open the server on port **7878** and sign in with the API token from the container log.
3. On the server, open **Hardware → GPU nodes**, add the GPU computer, and copy its token.
   On that computer, use **Choose where it runs or lend this GPU** in the desktop tray menu,
   or run `narratorforge node --hub http://<server>:7878` with
   `NARRATORFORGE_NODE_TOKEN` set. Use the same NarratorForge version and install both models
   on the node. See the [GPU node setup](docs/user/getting-started.md#using-another-computers-gpu).

Use a trusted LAN or an HTTPS reverse proxy for connections between computers. See the
[security model](docs/architecture/security.md) for what the server and node exchange.

## From recordings to a finished audiobook

1. In **Audiobook library**, import your recordings and EPUBs, then link each pair.
2. Transcribe the narration, build a dataset, review the clips, and export the dataset.
3. In **Narrators**, record consent for voice adaptation. In **Training studio**, try a
   50-step run and audition a checkpoint before committing to a longer run.
4. In **Production studio**, select an EPUB, choose the voice and sections, then click
   **Generate audiobook**. This queues the render and a chaptered M4B export.
5. In **Quality review**, run **Fix automatically**, audition recurring names, and listen to
   the remaining flags. After any retakes and the fresh export finish, download the M4B from
   **Production studio**.

[Step-by-step guide](docs/user/getting-started.md#producing-an-audiobook) ·
[Production and review details](docs/architecture/production.md)

## Project status

NarratorForge has rendered and exported a full-length novel with a trained voice. The output
had 105 chapters, a little over 21 hours of playback, and 157 of 7,467 passages flagged for
review. The export succeeded, and a full listening pass is still pending.

| Area | Verified so far |
|---|---|
| Speech and training | Unquantized BF16 VoxCPM2 generation, Whisper word checks, and LoRA runs up to 6,000 steps on an RTX 5090 |
| Desktop | Tauri app runs on Windows from source |
| Headless server | Linux and Windows CI passed, and the published container started on Unraid |
| GPU nodes | Server and node tested over TCP on one Windows computer, including real speech and word checks |

See the [known limitations](docs/development/limitations.md) and [roadmap](docs/development/roadmap.md)
for the remaining platform, remote GPU, and listening tests.

## Community

[Join Discord](https://discord.gg/BsUgBu65YG) to ask about setup, compare narration
settings, or share your audiobook workflow. For bug reports and feature requests,
use [GitHub Issues](https://github.com/ThyMystifiedSky/NarratorForge/issues/new/choose).

## Development

Rust owns the application and persistent state. Python workers run the models. The browser UI
and desktop shell share the same server and API.

```powershell
.\scripts\check.ps1
```

On Linux, run `./scripts/check.sh`. See [contributing](CONTRIBUTING.md) and
[AGENTS.md](AGENTS.md) before making changes.

- [Architecture](docs/architecture/overview.md), [HTTP API](docs/architecture/api.md),
  [worker protocol](contracts/worker-protocol.md), and [design decisions](docs/decisions/README.md)
- [CLI and development setup](docs/development/setup.md),
  [benchmarks](docs/development/benchmarking.md), and
  [Unraid Community Apps submission](docs/development/unraid-community-apps.md)
- [Vision](docs/vision.md), [project brief](docs/project-brief.md),
  [changelog](CHANGELOG.md), and [security policy](SECURITY.md)

## Responsible use and license

Use texts and recordings you have the rights to use, and obtain the narrator's consent
before adapting their voice. Training requires a recorded consent entry. Speech and
transcription run on your hardware. Optional dialogue attribution sends excerpts to the
language model endpoint you configure. [Security and privacy](docs/architecture/security.md)

NarratorForge is licensed under [GPL-3.0](LICENSE). See the
[third-party notices](THIRD_PARTY_NOTICES.md) for dependencies and model terms.
