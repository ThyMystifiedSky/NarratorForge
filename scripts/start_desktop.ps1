# Builds anything that changed and opens the NarratorForge desktop window.
# It runs NarratorForge inside the window's process, or shows the one already running.
$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $PSScriptRoot

function Assert-Success($what) {
    if ($LASTEXITCODE -ne 0) { throw "$what failed (exit code $LASTEXITCODE)." }
}

# The model environments, the trainer and the web interface are prepared the same way as for
# the browser version; -NoServe stops start.ps1 before it starts a server.
powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "start.ps1") -NoServe
Assert-Success "Preparing NarratorForge"

Write-Host "Building the desktop app (the first time takes a few minutes)..."
Push-Location $root
try {
    cargo build --release -p nf-desktop
    Assert-Success "Building the desktop app"
} finally {
    Pop-Location
}
Start-Process (Join-Path $root "target/release/narratorforge-desktop.exe")
