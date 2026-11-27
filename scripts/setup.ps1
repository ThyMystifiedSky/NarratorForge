# Reproducible developer setup from lockfiles. Installs nothing system-wide.
#   -SkipGpu  leaves out the VoxCPM2 environment (about 3 GB of PyTorch).
param([switch]$SkipGpu)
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
if (-not $SkipGpu) { Invoke-Step "workers/voxcpm" { uv sync --locked } }
Invoke-Step "." { cargo build --release --locked }
Write-Host "Done. Next: .\target\release\narratorforge.exe doctor"
