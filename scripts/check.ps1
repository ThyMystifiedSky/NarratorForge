# Everything CI runs, plus the VoxCPM2 worker tests when that environment is installed.
# Native tools write progress to stderr; success is judged by exit code, not by stderr.
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot

function Invoke-Step($directory, [scriptblock]$command) {
    Write-Host "--- $directory : $command"
    Push-Location (Join-Path $root $directory)
    try { & $command; if ($LASTEXITCODE -ne 0) { throw "check failed: $command" } }
    finally { Pop-Location }
}

Invoke-Step "." { cargo fmt --all --check }
Invoke-Step "." { cargo clippy --workspace --all-targets --locked -- -D warnings }
Invoke-Step "." { cargo test --workspace --locked }
Invoke-Step "workers/common" { uv run --locked pytest -q }
Invoke-Step "workers/common" { uv run --locked ruff check . ../voxcpm ../nanovllm ../transcription ../../benchmarks ../../crates ../../scripts }
Invoke-Step "workers/common" { uv run --locked ruff format --check . ../voxcpm ../nanovllm ../transcription ../../benchmarks ../../crates ../../scripts }
Invoke-Step "workers/common" { uv run --locked mypy nf_worker }
Invoke-Step "workers/common" { uv run --locked python ../../scripts/check_unraid.py }
if (Test-Path (Join-Path $root "workers/voxcpm/.venv")) {
    Invoke-Step "workers/voxcpm" { uv run --locked pytest -q }
}
if (Test-Path (Join-Path $root "workers/transcription/.venv")) {
    Invoke-Step "workers/transcription" { uv run --locked pytest -q }
}
# Uses the environment as built: `uv run` or `uv sync` could drop the compiled flash-attn.
if (Test-Path (Join-Path $root "workers/nanovllm/.venv")) {
    Invoke-Step "workers/nanovllm" { .\.venv\Scripts\python.exe -m pytest -q }
}
Invoke-Step "apps/web" { npm run lint }
Invoke-Step "apps/web" { npm run typecheck }
Invoke-Step "apps/web" { npm run test }
Invoke-Step "apps/web" { npm run build }
Write-Host "All checks passed."
