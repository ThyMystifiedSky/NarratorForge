# 0005: Native Windows first; Nano-vLLM deferred

**Context.** PyTorch 2.10.0+cu128 runs the official VoxCPM2 runtime on the RTX 5090 natively.

Nano-vLLM-VoxCPM (checked at `b839543`, PyPI 2.0.5) **supports native Windows on a single
GPU**; tensor parallelism is Linux only. It imports `flash-attn` at runtime and does not
install it on Windows. PyPI publishes `flash-attn` 2.8.3.post2 as source only, so Windows
needs a community wheel or a local build. This machine has MSVC 2022 Build Tools and CUDA
toolkit 13.2, while our PyTorch is built with CUDA 12.8, and PyTorch refuses to compile
extensions across a CUDA major version. The machine has no general-purpose WSL distribution
(only one belonging to another application, left untouched).

**Decision.** Ship the official runtime first. Do not install an unofficial binary, another
CUDA toolkit or a WSL distribution without the owner's approval.

**Options for Nano-vLLM, none tried yet.**
1. A separate environment with a CUDA 13.2 PyTorch build, compiling `flash-attn` from source
   against the installed toolkit. No new system software or third-party binaries. Whether it
   compiles on Windows is unknown.
2. Install CUDA toolkit 12.8 alongside 13.2 and compile against cu128.
3. Use a community wheel matching Python, PyTorch and CUDA.
4. Install Ubuntu in WSL2.

**Consequences.** No accelerated provider or comparison yet, and `torch.compile` is off.
