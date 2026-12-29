# Development setup

## Requirements

| Tool | Version |
|---|---|
| Rust (rustup) | `rust-toolchain.toml` selects 1.99.0 |
| Node.js | 22.12 or newer (tested with 26) |
| uv | 0.11 or newer |
| Python on PATH | 3.11+ (used by Rust tests) |
| NVIDIA driver | one supporting CUDA 12.8 or newer |

FFmpeg and FFprobe are needed to import audio (`winget install Gyan.FFmpeg` on Windows,
or your distribution's package). They are found through `NARRATORFORGE_FFMPEG_DIR`, `PATH`
or winget's folder. A CUDA toolkit is not needed; PyTorch wheels bundle the runtime.

## Windows (verified)

Install Visual Studio Build Tools with the C++ workload (for the MSVC linker), then:

```powershell
.\scripts\setup.ps1            # add -SkipGpu on a machine without an NVIDIA GPU
.\target\release\narratorforge.exe doctor
.\target\release\narratorforge.exe models download
.\target\release\narratorforge.exe serve
```

### Library folders

In `apps/web`, run `npm run typecheck` to use the TypeScript 7 compiler. The build
uses the same command. The compiler has the npm alias `typescript-compiler` so
`typescript-eslint` can still load the TypeScript 6 API it requires. The ESLint 10
peer override applies only to `eslint-plugin-jsx-a11y` 6.10.2. Remove it when
the plugin declares ESLint 10 support.

To import through the web UI, list your folders in `config.toml` in the data directory
(`narratorforge doctor` shows it); see `configs/config.example.toml`. Restart afterwards.

### Word checks

`setup.ps1` installs the transcription environment. Download its model once:

```powershell
.\target\release\narratorforge.exe models download whisper-large-v3
```

Without it, clips are generated and marked "not checked".

### Nano-vLLM, the faster engine (optional)

Needs Visual Studio 2022 with the C++ toolset and a CUDA 13 toolkit (`CUDA_PATH` set).

```powershell
.\scripts\build_nanovllm.ps1          # or: .\scripts\setup.ps1 -NanoVllm
```

It creates `workers\nanovllm\.venv`, compiles `flash-attn` from its source for your GPU
(tens of minutes the first time) and keeps the wheel in
`%LOCALAPPDATA%\NarratorForge\build\wheels`, so later runs take seconds. Running `uv sync` or
`uv run` in that folder can remove `flash-attn`; run the script again. See
[ADR 0005](../decisions/0005-native-windows-first.md).

## Linux (not yet verified)

Needs a C toolchain, `pkg-config` and OpenSSL development headers. The desktop crate also
needs WebKitGTK and friends (`libwebkit2gtk-4.1-dev libxdo-dev libayatana-appindicator3-dev
librsvg2-dev` on Debian and Ubuntu); `cargo build -p nf-cli` builds the server without them.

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

The official environment pins torch 2.10.0 (cu128); Nano-vLLM pins torch 2.11.0 (cu130). Check any change with:

```powershell
cd workers\voxcpm
uv run python -c "import torch; print(torch.__version__, torch.cuda.get_arch_list())"
```

`sm_120` must be listed for Blackwell.
