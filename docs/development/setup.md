# Development setup

## Requirements

| Tool | Version |
|---|---|
| Rust (rustup) | `rust-toolchain.toml` selects 1.99.0 |
| Node.js | 22.12 or newer (tested with 26) |
| uv | 0.11 or newer |
| Python on PATH | 3.11+ (used by Rust tests) |
| NVIDIA driver | one supporting CUDA 12.8 or newer |

FFmpeg is not needed yet. A CUDA toolkit is not needed; PyTorch wheels bundle the runtime.

## Windows (verified)

Install Visual Studio Build Tools with the C++ workload (for the MSVC linker), then:

```powershell
.\scripts\setup.ps1            # add -SkipGpu on a machine without an NVIDIA GPU
.\target\release\narratorforge.exe doctor
.\target\release\narratorforge.exe models download
.\target\release\narratorforge.exe serve
```

## Linux (not yet verified)

Needs a C toolchain, `pkg-config` and OpenSSL development headers.

```sh
./scripts/setup.sh             # add --skip-gpu without an NVIDIA GPU
./target/release/narratorforge doctor
```

## WSL2 (not yet verified)

Follow the Linux steps inside Ubuntu. Keep the repository, environments, models and datasets
in the Linux filesystem, not under `/mnt/c`. The NVIDIA Windows driver provides the GPU; do
not install a Linux display driver inside WSL.

## Day-to-day

```powershell
cargo run -p nf-cli -- serve          # API on :7878
cd apps/web; npm run dev              # UI on :5173, proxied to the API
```

Use a separate data directory for experiments:

```powershell
cargo run -p nf-cli -- --data-dir .\data serve
```

`./data` and `./models` are ignored by Git. A running server locks the executable, so stop it
before rebuilding.

## GPU compatibility

The VoxCPM2 environment pins torch 2.10.0 with the cu128 index. Check any change with:

```powershell
cd workers\voxcpm
uv run python -c "import torch; print(torch.__version__, torch.cuda.get_arch_list())"
```

`sm_120` must be listed for Blackwell.
