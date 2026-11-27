# Research: speech engines

Checked 2026-11-26. Projects are referenced for facts and APIs; no code was copied.

## VoxCPM / VoxCPM2 (Apache-2.0, active)
- Python 3.10 to 3.12, PyTorch 2.5+, CUDA 12+. Upstream lockfile: torch 2.10.0,
  transformers 5.3.0.
- Upstream quotes about 8 GB VRAM and a real-time factor near 0.3 on an RTX 4090 (about half
  that with Nano-vLLM). These are their numbers; ours are in
  [benchmarking](../development/benchmarking.md).
- Voice design (a parenthesised description), reference cloning, continuation with a
  transcript, streaming, LoRA and full fine-tuning.
- PyPI 2.0.3 lags the main branch (no `seed` argument, among other differences).
- Weights: one safetensors file plus a pickle-format `audiovae.pth`.

## Nano-vLLM-VoxCPM (MIT, active)
- Concurrent requests, streaming, runtime LoRA slots. Needs `flash-attn`; Triton on Windows
  via `triton-windows`. No tensor parallelism on Windows.
- Supports native Windows on one GPU. We compile `flash-attn` from source; see
  [ADR 0005](../decisions/0005-native-windows-first.md).
- A LoRA checkpoint in the official trainer's format loads (format test with a random adapter).
- PyPI 2.0.5 crashes in its LoRA path with Triton below 3.5; fixed upstream in `c5fdd54`.

## voxcpm-rs (Apache-2.0, small project)
- Rust with Burn; Vulkan or CPU. No CUDA backend is described, and BF16 weights are upcast to
  F32 on wgpu, so weight memory roughly doubles. Not a candidate for the primary path now.

## Qwen3-TTS (Apache-2.0)
- 0.6B and 1.7B models for custom voice, voice design and base cloning; fine-tuning from the
  base model. A plausible second provider later.

## vLLM-Omni (Apache-2.0, active)
- Serving framework covering TTS models; the VoxCPM project advertises VoxCPM2 support.
  Relevant for remote Linux servers later.
