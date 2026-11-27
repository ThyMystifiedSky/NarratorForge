# Providers and models

## Speech providers

`SpeechProvider` (`crates/providers`) exposes a descriptor with explicit capabilities,
availability, synthesis and unload. Capabilities describe what works **through
NarratorForge**.

| Provider | State | Synthesis | Voice design | Reference | Streaming | LoRA | Training |
|---|---|---|---|---|---|---|---|
| VoxCPM2 official runtime | Implemented, the baseline | yes | yes | yes | no | no | no |
| Nano-vLLM-VoxCPM | Not integrated; supports Windows but needs `flash-attn` ([ADR 0005](../decisions/0005-native-windows-first.md)) | | | | | | |
| voxcpm-rs, Qwen3-TTS, vLLM-Omni | Research only | | | | | | |

Upstream VoxCPM supports streaming, LoRA and training; they are not wired up yet.

## Planned interfaces

`crates/providers/src/planned.rs` declares traits for transcription, alignment, speaker
embedding, acoustic analysis, LLM analysis and training. **Nothing implements them.**

## Model management

Each model has a pinned revision with per-file size and SHA-256 (`crates/models`).

1. Look in `<models dir>/<org--repo>/<revision>`.
2. Otherwise reuse a complete snapshot in the Hugging Face cache, without modifying it.
3. Otherwise download into the models directory, with resume, and verify.

Verification is recorded with file timestamps, so it is repeated if a file changes. Workers
receive a local directory and run with Hugging Face offline mode.

## Precision and runtime settings

- BF16 language models and diffusion transformer; float32 AudioVAE (upstream's design).
- No quantization.
- `torch.compile` is off: it needs Triton, which is not set up on native Windows.
- The denoiser is off so that reference recordings are not altered.
- The published `voxcpm` 2.0.3 has no seed argument; the worker seeds torch directly. Same
  seed is intended to repeat results, but bit-exact reproducibility is **not verified**.
