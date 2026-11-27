# Fetches the official VoxCPM training script, which the published Python package leaves out.
# It is pinned to the release matching the installed package and verified by SHA-256, and is
# not part of this repository (upstream license: Apache-2.0).
# Native tools write progress to stderr; success is judged by exit code, not by stderr.
$ErrorActionPreference = "Continue"
$repository = "https://github.com/OpenBMB/VoxCPM"
# Tag 2.0.3.
$commit = "19b6bf7590025418821a86dcb817504e0ad7e5df"
$sha256 = "527741fa74865fc4d004bae9b800bf92bf1903682a0fab23ddd646f44b2f11cf"

$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root "workers\voxcpm\upstream\train_voxcpm_finetune.py"
if ((Test-Path $target) -and (Get-FileHash $target -Algorithm SHA256).Hash -eq $sha256) {
    Write-Host "The VoxCPM trainer is already in place."
    return
}
if (-not (Get-Command git -ErrorAction SilentlyContinue)) { throw "git is required to fetch the trainer" }

$work = Join-Path $env:TEMP ("nf-voxcpm-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory $work | Out-Null
try {
    git -C $work init -q
    git -C $work -c core.longpaths=true fetch -q --depth 1 $repository $commit
    if ($LASTEXITCODE -ne 0) { throw "git fetch failed" }
    # Exactly the stored bytes: no line-ending conversion.
    git -C $work -c core.autocrlf=false -c core.eol=lf checkout -q FETCH_HEAD -- scripts/train_voxcpm_finetune.py
    if ($LASTEXITCODE -ne 0) { throw "git checkout failed" }
    $fetched = Join-Path $work "scripts\train_voxcpm_finetune.py"
    $actual = (Get-FileHash $fetched -Algorithm SHA256).Hash
    if ($actual -ne $sha256) { throw "the fetched trainer does not match its pinned hash ($actual)" }
    New-Item -ItemType Directory -Force (Split-Path $target) | Out-Null
    Copy-Item $fetched $target -Force
    Write-Host "Fetched the VoxCPM trainer."
} finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
