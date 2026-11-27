# Sets up the Nano-vLLM environment on Windows, compiling flash-attn from its own source.
# Nothing is installed system-wide. Needs uv, git, Visual Studio C++ tools and a CUDA 13 toolkit.
#
#   -Archs    GPU compute capabilities to compile for, e.g. "120" or "90;120".
#             Default: those of the GPUs in this machine.
#   -Rebuild  Compile again even if a wheel from an earlier run exists.
#   -Jobs     Parallel compile jobs. Default: from free memory (one architecture) or upstream's own.
param(
    [string]$Archs = "",
    [switch]$Rebuild,
    [int]$Jobs = 0
)
# Native tools write progress to stderr; success is judged by exit code, not by stderr.
$ErrorActionPreference = "Continue"

$repository = "https://github.com/Dao-AILab/flash-attention"
# Tag v2.8.3.post2. A commit hash cannot be moved the way a tag can.
$commit = "49774b31c8d1172a5b28f72e9aed0f322bf4ccba"

$root = Split-Path -Parent $PSScriptRoot
$project = Join-Path $root "workers\nanovllm"
$python = Join-Path $project ".venv\Scripts\python.exe"
$build = Join-Path $env:LOCALAPPDATA "NarratorForge\build"
$source = Join-Path $build "flash-attention"

function Assert-Success($what) { if ($LASTEXITCODE -ne 0) { throw "$what failed (exit code $LASTEXITCODE)" } }

foreach ($tool in "git", "uv", "nvidia-smi") {
    if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { throw "$tool is required but was not found" }
}

if (-not $env:CUDA_PATH -or -not (Test-Path (Join-Path $env:CUDA_PATH "bin\nvcc.exe"))) {
    throw "CUDA_PATH must point to a CUDA toolkit containing nvcc"
}
$nvcc = & (Join-Path $env:CUDA_PATH "bin\nvcc.exe") -V | Out-String   # one string, not a list of lines
if ($nvcc -notmatch "release 13\.") {
    throw "A CUDA 13 toolkit is required to match the cu130 build of PyTorch"
}

if (-not $Archs) {
    $Archs = (nvidia-smi --query-gpu=compute_cap --format=csv,noheader |
        ForEach-Object { $_.Trim().Replace(".", "") } | Sort-Object -Unique) -join ";"
    Assert-Success "reading GPU compute capability"
}

Write-Host "--- Python environment"
Push-Location $project
uv sync --locked
$code = $LASTEXITCODE
Pop-Location
if ($code -ne 0) { throw "uv sync failed" }

$wheels = Join-Path $build ("wheels\flash-attn-" + $commit.Substring(0, 12) + "-torch2.11-cu13-sm" + $Archs.Replace(";", "_"))
$wheel = Get-ChildItem $wheels -Filter "flash_attn-*.whl" -ErrorAction SilentlyContinue | Select-Object -First 1

if ($Rebuild -or -not $wheel) {
    Write-Host "--- compiler environment"
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path $vswhere)) { throw "Visual Studio C++ build tools are required" }
    # Prefer Visual Studio 2022, which CUDA 13 is known to support.
    $vs = & $vswhere -products * -version "[17.0,18.0)" -latest -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (-not $vs) { throw "Visual Studio 2022 C++ build tools were not found" }
    $vcvars = Join-Path $vs "VC\Auxiliary\Build\vcvars64.bat"
    cmd /c "`"$vcvars`" >nul && set" | ForEach-Object {
        if ($_ -match "^([^=]+)=(.*)$") { Set-Item -Path "env:$($Matches[1])" -Value $Matches[2] }
    }
    if (-not (Get-Command cl -ErrorAction SilentlyContinue)) { throw "vcvars64.bat did not provide cl.exe" }

    Write-Host "--- flash-attn source at $commit"
    if (-not (Test-Path (Join-Path $source ".git"))) {
        New-Item -ItemType Directory -Force $source | Out-Null
        git -C $source init -q; Assert-Success "git init"
        git -C $source remote add origin $repository; Assert-Success "git remote add"
    }
    git -C $source -c core.longpaths=true fetch -q --depth 1 origin $commit; Assert-Success "git fetch"
    git -C $source -c core.longpaths=true checkout -q --force $commit; Assert-Success "git checkout"
    # Only the CUDA headers; the other submodule is for AMD GPUs.
    git -C $source -c core.longpaths=true submodule update --init --depth 1 csrc/cutlass; Assert-Success "submodule update"

    uv pip install --python $python setuptools wheel packaging psutil ninja
    Assert-Success "installing build tools"

    $env:FLASH_ATTENTION_FORCE_BUILD = "TRUE"   # otherwise setup.py downloads a prebuilt wheel
    $env:FLASH_ATTN_CUDA_ARCHS = $Archs
    # Upstream's setup.py also fetches AMD's composable_kernel on CUDA builds, whose file names
    # exceed Windows path limits. These two settings only stop that download; they are read by
    # the AMD code path, which a CUDA build never takes.
    $env:FLASH_ATTENTION_TRITON_AMD_ENABLE = "TRUE"
    $env:FLASH_ATTENTION_SKIP_CK_BUILD = "TRUE"
    $env:DISTUTILS_USE_SDK = "1"
    # CUDA 13 headers require MSVC's conforming preprocessor; cl.exe reads options from CL.
    $env:CL = "/Zc:preprocessor"
    $env:PATH = (Split-Path $python) + ";" + $env:PATH   # so that ninja is found

    if ($Jobs -le 0 -and $Archs -notmatch ";") {
        # Upstream budgets 9 GB per job, which assumes several architectures at once. One
        # architecture needs far less, so allow a job per 4 GB of free memory.
        $freeGb = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB
        $Jobs = [int][Math]::Max(1, [Math]::Min([Math]::Floor($freeGb / 4), [Environment]::ProcessorCount / 2))
    }
    if ($Jobs -gt 0) { $env:MAX_JOBS = "$Jobs" }
    Write-Host "--- compiling for sm_$Archs with $($env:MAX_JOBS) parallel jobs (can take over half an hour)"
    Remove-Item -Recurse -Force $wheels -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force $wheels | Out-Null
    Push-Location $source
    & $python setup.py bdist_wheel --dist-dir $wheels
    $code = $LASTEXITCODE
    Pop-Location
    # flash_attn also reads the AMD switch when imported, so it must not outlive the build.
    Remove-Item env:FLASH_ATTENTION_TRITON_AMD_ENABLE, env:FLASH_ATTENTION_SKIP_CK_BUILD, env:CL
    if ($code -ne 0) { throw "compiling flash-attn failed (exit code $code)" }
    $wheel = Get-ChildItem $wheels -Filter "flash_attn-*.whl" | Select-Object -First 1
}

Write-Host "--- installing $($wheel.Name)"
uv pip install --python $python --no-deps $wheel.FullName
Assert-Success "installing flash-attn"
& $python -I -c "import torch, flash_attn; print('flash-attn', flash_attn.__version__, 'torch', torch.__version__)"
Assert-Success "importing flash-attn"
Write-Host "Done. Note that a later 'uv sync' in workers\nanovllm removes flash-attn; run this script again."
