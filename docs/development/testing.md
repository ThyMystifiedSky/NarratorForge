# Testing

`scripts/check.ps1` or `scripts/check.sh` runs everything.

| Suite | Command | Needs |
|---|---|---|
| Rust unit and integration | `cargo test --workspace` | `python` on PATH |
| Protocol runtime | `uv run pytest` in `workers/common` | |
| VoxCPM worker | `uv run pytest` in `workers/voxcpm` | the GPU environment (no GPU use) |
| Web | `npm run lint`, `typecheck`, `test` in `apps/web` | |

Covered: migrations, state transitions, claiming, crash recovery, cancellation, retries,
VRAM waiting, worker crashes, hangs and timeouts, protocol fixtures on both sides, model
verification and cache reuse, configuration, API validation, authentication, origin and host
guards, and the synthesis pipeline end to end with a stand-in worker.

## GPU smoke test (manual)

```powershell
.\target\release\narratorforge.exe synth --text "A short test." --out test.wav
```

Run it after changing the worker, the protocol runtime or any GPU dependency. The stand-in
workers do not import NumPy or PyTorch, so they cannot catch that class of failure.

The Nano-vLLM worker tests run with the already built environment
(`.venv\Scripts\python.exe -m pytest`), because `uv run` could drop the compiled extension.
Real-GPU checks for it are in [benchmarking](benchmarking.md).

## Not covered

Model download against the real network, browser end-to-end tests, GPU tests in CI, and
subjective audio quality.

Fixtures must be synthetic or clearly licensed. Never commit recordings or books.
