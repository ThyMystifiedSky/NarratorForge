# Builds anything that changed, starts NarratorForge and opens it in the browser.
# -NoServe prepares everything but starts nothing; the desktop app uses it.
param([switch]$NoBrowser, [switch]$NoServe)
# npm and cargo write ordinary warnings and progress to stderr, which "Stop" would treat
# as failure when output is redirected. Each step checks its exit code instead.
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot
$url = "http://127.0.0.1:7878"

function Assert-Success($what) {
    if ($LASTEXITCODE -ne 0) { throw "$what failed (exit code $LASTEXITCODE)." }
}

# A running server holds the program file open, so it cannot be rebuilt: just show it.
try {
    $health = Invoke-RestMethod -Uri "$url/api/health" -TimeoutSec 2
    if ($health.status -eq "ok") {
        if ($NoServe) { return }
        Write-Host "NarratorForge is already running. Opening it."
        Write-Host "To use a newer version, close its window first."
        if (-not $NoBrowser) { Start-Process $url }
        return
    }
} catch {
    # Nothing is listening; start it below.
}

foreach ($tool in "cargo", "npm") {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
        throw "$tool was not found. See docs/development/setup.md."
    }
}

# The model environments are per folder and are not part of git, so a fresh copy has none.
foreach ($environment in "voxcpm", "transcription") {
    $directory = Join-Path $root "workers/$environment"
    if (Test-Path (Join-Path $directory ".venv/Scripts/python.exe")) { continue }
    if (-not (Get-Command uv -ErrorAction SilentlyContinue)) {
        Write-Warning "uv was not found, so the $environment environment cannot be installed."
        continue
    }
    Write-Host "Installing the $environment environment (first run only; can download several GB)..."
    Push-Location $directory
    try {
        uv sync --locked
        Assert-Success "Installing the $environment environment"
    } finally {
        Pop-Location
    }
}

# Training needs the official script; without it everything else still works.
powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "fetch_trainer.ps1")
if ($LASTEXITCODE -ne 0) { Write-Warning "The trainer could not be fetched; training is unavailable." }

Write-Host "Building the web interface..."
Push-Location (Join-Path $root "apps/web")
try {
    if (-not (Test-Path "node_modules")) {
        npm ci
        Assert-Success "Installing web packages"
    }
    npm run build --silent
    Assert-Success "Building the web interface"
} finally {
    Pop-Location
}

if ($NoServe) { return }

Write-Host "Building NarratorForge (the first time takes a few minutes)..."
Push-Location $root
try {
    cargo build --release -p nf-cli
    Assert-Success "Building NarratorForge"
    Write-Host "Starting. Close this window to stop NarratorForge."
    $options = @("serve")
    if (-not $NoBrowser) { $options += "--open" }
    & (Join-Path $root "target/release/narratorforge.exe") @options
    Assert-Success "NarratorForge"
} finally {
    Pop-Location
}
