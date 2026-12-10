# NarratorForge

A local-first studio for learning narration from audiobooks you are authorized to use, and
producing new audiobooks with it. Rust application core, Python only for machine learning.

On Windows, double-click **Start NarratorForge.cmd** ([getting started](docs/user/getting-started.md)).

**Status: early foundation.** NarratorForge can generate speech with VoxCPM2 on an NVIDIA GPU,
build training datasets from audiobooks and ebooks, run LoRA training on them, and turn an
ebook into a chaptered audiobook. Whether a trained voice or a produced book sounds good is
**not yet known**: no long training run or full book has been made. See [what works](#what-works-today).

## What works today

| Area | State |
|---|---|
| VoxCPM2 2B speech, unquantized BF16, 48 kHz | Verified on Windows 11 with an RTX 5090, about real-time speed |
| Word check: clips are transcribed, and regenerated when words were added or lost | Verified against real defects ([rules](docs/decisions/0007-check-speech-by-transcription.md)) |
| Voice design from a description | Verified to generate (quality not evaluated) |
| Conditioning on a reference clip (CLI only, consent required) | Verified to generate (similarity not measured) |
| Pinned model download with checksums, Hugging Face cache reuse | Download verified; cache reuse unit-tested |
| Persistent jobs: priorities, dependencies, cancel, retry, crash recovery | Tested |
| GPU/host monitoring and VRAM-aware dispatch | Working on one NVIDIA GPU |
| REST API, live events, web UI, CLI | Working |
| Nano-vLLM engine, about twice as fast (opt-in, built from source) | Working on Windows with an RTX 5090 |
| Audiobook and EPUB import with chapters, metadata, duplicate detection | Tested with generated fixtures and a few real books; not yet a whole collection |
| Transcription, ebook alignment, training datasets with review and export | Run on one real 32 h audiobook with and without its ebook; clip edges spot-checked ([details](docs/architecture/datasets.md)) |
| LoRA training with stop and resume; speaking with a trained checkpoint | Runs of up to 40 steps verified, in both engines ([details](docs/architecture/training.md)); quality not evaluated |
| Audiobook production: resumable generation, passage review, M4B, MP3 and FLAC export | Verified on a five-passage test book ([details](docs/architecture/production.md)) |
| Series, a shared cast and dialogue attribution | Checked on a short public-domain excerpt ([details](docs/architecture/characters.md)) |
| Narrator profiles with recorded consent | Tested with test data |
| Desktop app (Tauri 2) | Runs on Windows: its own server, an existing one, or a remote one |
| GPU nodes: a server uses another computer's GPU, and the desktop app can lend its GPU | Tested with server and node on one Windows computer over TCP, including real speech |
| Docker image for a headless server, and an Unraid Community Applications template | Written, never built; [Unraid guide](docs/user/unraid.md) |

Details and caveats: [known limitations](docs/development/limitations.md).

## Quick start (Windows)

Requires Rust, Node 22.12+, [uv](https://docs.astral.sh/uv/), Python, and an NVIDIA driver.
See [setup](docs/development/setup.md) for versions and other platforms.

```powershell
.\scripts\setup.ps1                                   # add -NanoVllm for the faster engine
.\target\release\narratorforge.exe doctor             # check the machine
.\target\release\narratorforge.exe models download    # about 5 GB, checksum verified
.\target\release\narratorforge.exe models download whisper-large-v3   # 3 GB, word checks
.\target\release\narratorforge.exe serve              # http://127.0.0.1:7878
```

Without the web UI:

```powershell
.\target\release\narratorforge.exe synth --text "The tide was turning." --out hello.wav
```

## Tests

```powershell
.\scripts\check.ps1
```

## Responsible use

Only use recordings and texts you have the rights to use, including the narrator's consent for
voice adaptation. NarratorForge does not circumvent DRM, and does not send your text or audio
anywhere.

## Documentation

- [Vision](docs/vision.md) and [project plan](docs/development/roadmap.md)
- [Project brief](docs/project-brief.md): the original instructions
- [Architecture](docs/architecture/overview.md) and [decisions](docs/decisions/README.md)
- [Getting started](docs/user/getting-started.md)
- [Environment report](docs/development/environment-report.md) and [benchmarks](docs/development/benchmarking.md)
- [Research notes](docs/research/speech-engines.md)
- [Contributing](CONTRIBUTING.md), [security](SECURITY.md), [third-party notices](THIRD_PARTY_NOTICES.md)

## License

See [LICENSE.md](LICENSE.md).
