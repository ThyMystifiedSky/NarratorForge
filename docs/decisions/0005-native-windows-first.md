# 0005: Native Windows, with Nano-vLLM built from source

**Context.** The official VoxCPM2 runtime runs natively on the RTX 5090 with PyTorch
2.10.0+cu128. Nano-vLLM-VoxCPM supports native Windows on one GPU (tensor parallelism is Linux
only) but needs `flash-attn`, which publishes no Windows binaries: PyPI has source only and its
GitHub releases carry Linux wheels. The owner chose to build from source and not to use WSL2.

**Decision.** Run both engines natively, each in its own environment.

- `workers/nanovllm` uses PyTorch 2.11.0+cu130 so that extensions compile against the
  installed CUDA 13.2 toolkit (PyTorch refuses a major version mismatch with cu128).
- `scripts/build_nanovllm.ps1` compiles `flash-attn` at a pinned commit (v2.8.3.post2) for the
  machine's GPU. Nothing is installed system-wide.
- Nano-vLLM is pinned to commit `b839543`, not PyPI 2.0.5, whose LoRA path crashes on the
  Triton version Windows is limited to.
- The official runtime remains the default and the quality reference.

**Build workarounds, all confined to the script.**

| Problem | Remedy |
|---|---|
| CUDA 13 headers reject MSVC's traditional preprocessor | `CL=/Zc:preprocessor` |
| `setup.py` fetches AMD's library on CUDA builds; its paths exceed Windows limits | Its AMD switches, cleared after the build |
| `setup.py` downloads a prebuilt wheel by default | `FLASH_ATTENTION_FORCE_BUILD=TRUE` |
| Default job count assumes several GPU architectures | Jobs sized from free memory |

**Consequences.** Setting up the faster engine needs Visual Studio 2022 C++ tools, a CUDA 13
toolkit and some patience (the first compile takes tens of minutes). `uv sync` in that
environment removes `flash-attn`; rerun the script. Upgrades of either pin need the script and
the tests in [benchmarking](../development/benchmarking.md) rerun.
