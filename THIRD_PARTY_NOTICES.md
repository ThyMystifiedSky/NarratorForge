# Third-party notices

NarratorForge uses third-party software and models as declared dependencies. No third-party
source code is copied or vendored into this repository.

- Software: [docs/third-party/dependencies.md](docs/third-party/dependencies.md)
- Models: [docs/third-party/models.md](docs/third-party/models.md)

Principal components:

| Component | Copyright / project | License |
|---|---|---|
| VoxCPM (runtime and VoxCPM2 weights) | OpenBMB | Apache-2.0 |
| PyTorch, torchaudio, torchcodec | PyTorch contributors | BSD-style |
| Transformers | Hugging Face | Apache-2.0 |
| FFmpeg (run as a separate program, not distributed) | FFmpeg developers; Gyan build | GPL-3.0 |
| faster-whisper and CTranslate2 | SYSTRAN, OpenNMT | MIT |
| Whisper large-v3 weights | OpenAI (converted by SYSTRAN) | MIT |
| CUDA libraries from NVIDIA's Python wheels | NVIDIA | NVIDIA proprietary license |
| PyAV (bundles FFmpeg libraries) | PyAV and FFmpeg authors | BSD-3-Clause; FFmpeg LGPL/GPL |
| Nano-vLLM-VoxCPM | Guoyang Zeng | MIT |
| FlashAttention (compiled locally, not distributed) | Tri Dao and contributors | BSD-3-Clause |
| CUTLASS (build time) | NVIDIA | BSD-3-Clause |
| Triton (triton-windows) | OpenAI and contributors | MIT |
| Axum, Tokio, Tower | Tokio contributors | MIT |
| SQLx | LaunchBadge and contributors | MIT or Apache-2.0 |
| SQLite (bundled by libsqlite3-sys) | SQLite authors | Public domain |
| React | Meta and contributors | MIT |
| wavesurfer.js | katspaugh and contributors | BSD-3-Clause |
| Lucide | Lucide contributors | ISC |
| shadcn/ui (component conventions) | shadcn | MIT |

Distributing binaries or an installer will require bundling the full license texts. That has
not been prepared, because nothing is distributed yet.
