# Providers and models

## Speech providers

`SpeechProvider` (`crates/providers`) exposes a descriptor with explicit capabilities,
availability, synthesis and unload. Capabilities describe what works **through
NarratorForge**.

| Provider id | Engine | State | Synthesis | Voice design | Reference | Streaming | LoRA | Training |
|---|---|---|---|---|---|---|---|---|
| `voxcpm2-native` | Official runtime | Default and quality reference | yes | yes | yes | no | yes | no |
| `voxcpm2-nanovllm` | Nano-vLLM | Working, opt-in | yes | yes | yes | no | yes | no |
| | voxcpm-rs, Qwen3-TTS, vLLM-Omni | Research only | | | | | | |

A request names its provider (`provider` in the API, `--provider` on the command line). If it
is unavailable the request is rejected; engines are never substituted silently. Only one
engine's model is loaded at a time.

### How the engines differ

| | Official | Nano-vLLM |
|---|---|---|
| AudioVAE decoder precision | float32 | **float16** (upstream's choice) |
| Retries implausibly long output | yes | no |
| Diffusion steps | per request | fixed at engine start (changing it restarts the engine) |
| Cancel | kills the worker | stops between chunks, then restarts the engine |
| PyTorch memory counters | reported | not visible; device memory is measured |
| Batching | none | many concurrent sequences (**not used by NarratorForge yet**) |
| VRAM | about 7 GB measured | about 11.5 GB with the 12 GiB budget |

The same text and seed give **different audio** on the two engines.

A trained adapter is given when the engine loads, so changing voices reloads the model.
Training is a separate job, not a speech provider ([training](training.md)).
Upstream also supports streaming on both engines; it is not
wired into NarratorForge yet.

## Transcription

`Transcriber` is implemented by `WhisperWorker` (`workers/transcription`): Faster-Whisper
large-v3 on CTranslate2 at float16, with the CUDA 12 libraries taken from NVIDIA's Python
wheels. It is used to [check generated speech](../decisions/0007-check-speech-by-transcription.md)
and returns word timestamps, which later alignment work can use. Speech engines and the
transcriber share one worker lifecycle (`crates/providers/src/slot.rs`).

## Planned interfaces

`crates/providers/src/planned.rs` declares traits for alignment, speaker
embedding, acoustic analysis, LLM analysis and training. **Nothing implements them.**

## Model management

Each model has a pinned revision with per-file size and SHA-256 (`crates/models`).

1. Look in `<models dir>/<org--repo>/<revision>`.
2. Otherwise reuse a complete snapshot in the Hugging Face cache, without modifying it.
3. Otherwise download into the models directory, with resume, and verify.

Verification is recorded with file timestamps, so it is repeated if a file changes. Workers
receive a local directory and run with Hugging Face offline mode.

## Precision and runtime settings

- BF16 language models and diffusion transformer on both engines; see the table for the AudioVAE.
- No quantization.
- `torch.compile` is off: it needs Triton, which is not set up on native Windows.
- The denoiser is off so that reference recordings are not altered.
- The published `voxcpm` 2.0.3 has no seed argument; the worker seeds torch directly. With the
  official runtime a fixed seed reproduced audio bit for bit in the LoRA test; Nano-vLLM
  repeats were close but not identical (maximum sample difference 0.0004).
