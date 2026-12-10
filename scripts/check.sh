#!/usr/bin/env sh
# Everything CI runs, plus the VoxCPM2 worker tests when that environment is installed.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cd "$root/workers/common"
uv run --locked pytest -q
uv run --locked ruff check . ../voxcpm ../nanovllm ../transcription ../../benchmarks ../../crates ../../scripts
uv run --locked ruff format --check . ../voxcpm ../nanovllm ../transcription ../../benchmarks ../../crates ../../scripts
uv run --locked mypy nf_worker
uv run --locked python ../../scripts/check_unraid.py
if [ -d "$root/workers/voxcpm/.venv" ]; then
    (cd "$root/workers/voxcpm" && uv run --locked pytest -q)
fi
if [ -d "$root/workers/transcription/.venv" ]; then
    (cd "$root/workers/transcription" && uv run --locked pytest -q)
fi
cd "$root/apps/web"
npm run lint
npm run typecheck
npm run test
npm run build
echo "All checks passed."
