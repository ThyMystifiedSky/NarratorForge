# Environment report

Inspected 2026-11-26 on the primary development workstation.

## Hardware and system

| Item | Value |
|---|---|
| OS | Windows 11 Pro (26200) |
| CPU | AMD Ryzen 9 9950X3D, 32 threads |
| Memory | 61.4 GB usable |
| GPU | NVIDIA GeForce RTX 5090, 32607 MiB, compute capability 12.0 |
| Driver | 621.24; NVML reports CUDA 13.5 |
| Disk | about 3.5 TB free on the system drive |

For most of the session a game held about 15 to 16 GB of VRAM and kept the GPU 60 to 95%
busy. It was left running. It closed near the end, and the benchmark was repeated with about
5 GB in use by the desktop.

## Tools found (reused, not reinstalled)

git 2.45.1 · rustup with Rust 1.97, 1.98 and 1.99 · Node 26.13.0, npm 11.20.0 · uv 0.11.15 ·
Python 3.12.10 · CUDA toolkit 13.2 (not required by the PyTorch wheels) · Visual Studio 2022
Build Tools · Ollama 0.40.15 with `qwen3.8:27b` · GitHub CLI.

## Installed later

FFmpeg 9.1 (Gyan full build, GPL-3.0) through winget, with the owner's approval, on
2026-11-27.

## Not present

Docker · a general-purpose WSL2 distribution (only
`salad-enterprise-linux`, which belongs to another application) · llama.cpp server.

## Model caches

The Hugging Face cache held unrelated models and no VoxCPM2. No ModelScope cache.

## What was added

- uv downloaded a managed CPython 3.11 and created `workers/*/.venv` (several GB, mostly
  PyTorch).
- VoxCPM2 (about 4.6 GB) in `%LOCALAPPDATA%\NarratorForge\data\models`.
- Cargo and npm dependencies in their usual caches.

No system settings or system-wide software were changed. Running `ollama list` during
inspection started the Ollama application.

## PyTorch on Blackwell: verified

```
torch 2.10.0+cu128, CUDA 12.8
arch list: sm_70 sm_75 sm_80 sm_86 sm_90 sm_100 sm_120
device: NVIDIA GeForce RTX 5090, capability (12, 0), BF16 supported
BF16 matrix multiply on the GPU: ok
VoxCPM2 generation: ok (backbone bfloat16, AudioVAE float32)
```

## Nano-vLLM environment: verified

```
torch 2.11.0+cu130, arch list includes sm_120
flash-attn 2.8.3.post2, compiled from commit 49774b31 with nvcc 13.2 and MSVC 14.44 for sm_120
attention kernels agree with PyTorch within BF16 rounding (max error 0.009 on values up to 4.0)
nano-vllm-voxcpm 2.0.5.post5 (commit b839543), triton-windows 3.4.0
```

## Transcription environment: verified

faster-whisper 1.2.1, ctranslate2 4.9.1, CUDA 12 cuBLAS and cuDNN 9 from NVIDIA's wheels;
Whisper large-v3 at float16 runs on the RTX 5090 (3 s load, about 4.3 GB).

## Resolved versions

Rust 1.99.0 (pinned by `rust-toolchain.toml`): axum 0.8.9, tokio 1.54.1, tower-http 0.7.1,
sqlx 0.9.1 (libsqlite3-sys 0.40.0), reqwest 0.13.5, serde 1.0.229, clap 4.6.10,
nvml-wrapper 0.13.0, process-wrap 11.0.0, sysinfo 0.40.4, sha2 0.11.2.

Web: React 19.3.1, React Router 8.5.3, TanStack Query 5.108.4, Zustand 5.1.0,
React Hook Form 7.92.0, Zod 4.6.7, wavesurfer.js 8.1.1, Tailwind 4.3.5, Vite 8.4.0,
TypeScript 6.0.3, Vitest 5.1.2, ESLint 9.39.5.

Python (VoxCPM2 worker, Python 3.11): voxcpm 2.0.3, torch and torchaudio 2.10.0+cu128,
torchcodec 0.10.0, transformers 5.3.0.

Full list: [dependencies](../third-party/dependencies.md).

Two version choices are deliberate compromises: TypeScript 6.0 because `typescript-eslint`
does not support 7 yet, and ESLint 9 (marked unsupported upstream) because
`eslint-plugin-jsx-a11y` does not support 10.
