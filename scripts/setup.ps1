# Reproducible developer setup from lockfiles. Installs nothing system-wide.
#   -SkipGpu   leaves out the GPU environments (several GB of PyTorch).
#   -NanoVllm  also builds the faster Nano-vLLM engine, compiling flash-attn from source.
#              Needs Visual Studio 2022 C++ tools and a CUDA 13 toolkit.
param([switch]$SkipGpu, [switch]$NanoVllm)
# Native tools write progress to stderr; success is judged by exit code, not by stderr.
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot

function Invoke-Step($directory, [scriptblock]$command) {
    Push-Location (Join-Path $root $directory)
    try { & $command; if ($LASTEXITCODE -ne 0) { throw "step failed in $directory" } }
    finally { Pop-Location }
}

foreach ($tool in "cargo", "node", "npm", "uv", "python") {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool is required but was not found" }
}
Invoke-Step "apps/web" { npm ci }
Invoke-Step "apps/web" { npm run build }
Invoke-Step "workers/common" { uv sync --locked }
if (-not $SkipGpu) {
    Invoke-Step "workers/voxcpm" { uv sync --locked }
    # The official training script, pinned and verified.
    Invoke-Step "." { powershell -NoProfile -ExecutionPolicy Bypass -File scriptsetch_trainer.ps1 }
    Invoke-Step "workers/transcription" { uv sync --locked }
}
Invoke-Step "." { cargo build --release --locked }
if ($NanoVllm -and -not $SkipGpu) {
    Invoke-Step "." { powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build_nanovllm.ps1 }
}
Write-Host "Done. Next: .\target\release\narratorforge.exe doctor"
