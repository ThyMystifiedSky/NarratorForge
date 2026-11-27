#!/usr/bin/env sh
# Reproducible developer setup from lockfiles. Pass --skip-gpu to leave out PyTorch.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
for tool in cargo node npm uv python3; do
    command -v "$tool" >/dev/null || { echo "$tool is required but was not found" >&2; exit 1; }
done
(cd "$root/apps/web" && npm ci && npm run build)
(cd "$root/workers/common" && uv sync --locked)
if [ "${1:-}" != "--skip-gpu" ]; then
    (cd "$root/workers/voxcpm" && uv sync --locked)
    (cd "$root/workers/transcription" && uv sync --locked)
fi
(cd "$root" && cargo build --release --locked)
echo "Done. Next: ./target/release/narratorforge doctor"
