<#
.SYNOPSIS
    Reclaim disk space from build and test artifacts.

.DESCRIPTION
    Removes generated artifacts, never tracked sources.

    Default (light) mode prunes rebuildable caches: the incremental
    compilation directories, stale test executables and objects in
    target/debug/deps, native executables left beside sources, and
    diagnostic logs under .local older than -KeepLogDays.

    -Full also runs `cargo clean`, removing the whole target directory.
    The next build recompiles everything (~5 minutes for trc, plus the
    native runtime).

    The script refuses to delete anything while a build or test process is
    running, so it is safe to schedule periodically.

.EXAMPLE
    pwsh scripts/clean-artifacts.ps1
    pwsh scripts/clean-artifacts.ps1 -Full
#>
[CmdletBinding()]
param(
    [switch]$Full,
    [int]$KeepLogDays = 7,
    [int]$KeepDepsDays = 3
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot

$busy = Get-Process -ErrorAction SilentlyContinue | Where-Object {
    $_.ProcessName -match '^(cargo|rustc|trc|link|cc1|cc1plus|clang|lld-link|rustdoc)' -or
    $_.ProcessName -like 'stdlib_runtest*' -or
    $_.ProcessName -like 'native_*' -or
    $_.ProcessName -like 'wasm_*' -or
    $_.ProcessName -like 'demos_*' -or
    $_.ProcessName -like '*_native'
}
if ($busy) {
    $names = ($busy | Select-Object -ExpandProperty ProcessName -Unique) -join ', '
    Write-Host "Skipping cleanup: build/test processes running ($names)"
    exit 0
}

# Serialize runs: the daily light and weekly full clean can catch up at the
# same instant and delete each other's files mid-walk. A named mutex is
# released automatically if a run dies, so it cannot go stale.
$mutex = [System.Threading.Mutex]::new($false, "Global\TitrateCleanArtifacts")
$acquired = $false
try {
    $acquired = $mutex.WaitOne(0)
} catch [System.Threading.AbandonedMutexException] {
    $acquired = $true
}
if (-not $acquired) {
    Write-Host "Skipping cleanup: another cleanup run is active"
    exit 0
}

$script:freed = 0L
function Remove-Generated {
    param([string]$Path, [switch]$Recurse)
    if (-not (Test-Path -LiteralPath $Path)) { return }
    try {
        $item = Get-Item -LiteralPath $Path -Force
        $size = if ($item.PSIsContainer) {
            [long]((Get-ChildItem -LiteralPath $Path -Recurse -File -Force -ErrorAction SilentlyContinue |
                Measure-Object Length -Sum).Sum)
        } else {
            [long]$item.Length
        }
        if ($Recurse) {
            Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction SilentlyContinue
        } else {
            Remove-Item -LiteralPath $Path -Force -ErrorAction SilentlyContinue
        }
        if (-not (Test-Path -LiteralPath $Path)) { $script:freed += $size }
    } catch {
        Write-Warning "Could not remove ${Path}: $($_.Exception.Message)"
    }
}

$target = Join-Path $repoRoot "target"
$cutoffDeps = (Get-Date).AddDays(-$KeepDepsDays)
$cutoffLogs = (Get-Date).AddDays(-$KeepLogDays)

if ($Full) {
    if (Test-Path -LiteralPath $target) {
        $size = [long]((Get-ChildItem -LiteralPath $target -Recurse -File -Force -ErrorAction SilentlyContinue |
            Measure-Object Length -Sum).Sum)
        $cleanOutput = cargo clean 2>&1
        $cleanCode = $LASTEXITCODE
        $cleanOutput | Out-Host
        if ($cleanCode -ne 0) {
            Write-Warning "cargo clean failed (exit $cleanCode); target may still be in use"
        }
        if (-not (Test-Path -LiteralPath $target)) { $script:freed += $size }
    }
} elseif (Test-Path -LiteralPath $target) {
    # Incremental state is pure cache and usually the largest rebuildable chunk.
    foreach ($dir in @("debug\incremental", "release\incremental", "debug\build", "release\build")) {
        Remove-Generated (Join-Path $target $dir) -Recurse
    }
    # Stale test/bin executables and their object files.
    $deps = Join-Path $target "debug\deps"
    if (Test-Path -LiteralPath $deps) {
        Get-ChildItem -LiteralPath $deps -File -Force -ErrorAction SilentlyContinue |
            Where-Object { $_.LastWriteTime -lt $cutoffDeps -and $_.Extension -in @('.exe', '.pdb', '.o', '.obj', '.d') } |
            ForEach-Object { Remove-Generated $_.FullName }
    }
    # Native executables left beside sources by ad-hoc `trc --native` runs.
    foreach ($dir in @($target, (Join-Path $repoRoot "trc"), (Join-Path $repoRoot "examples"), (Join-Path $repoRoot "demos"))) {
        if (-not (Test-Path -LiteralPath $dir)) { continue }
        Get-ChildItem -LiteralPath $dir -File -Filter '*_native.exe' -ErrorAction SilentlyContinue |
            ForEach-Object { Remove-Generated $_.FullName }
    }
    # Scratch sources/artifacts from ad-hoc runs at the target root.
    if (Test-Path -LiteralPath $target) {
        Get-ChildItem -LiteralPath $target -File -ErrorAction SilentlyContinue |
            Where-Object { $_.Extension -eq '.tr' -or $_.Name -like '--nocapture.*' } |
            ForEach-Object { Remove-Generated $_.FullName }
    }
}

# Diagnostic logs written during triage sessions.
$local = Join-Path $repoRoot ".local"
if (Test-Path -LiteralPath $local) {
    Get-ChildItem -LiteralPath $local -File -ErrorAction SilentlyContinue |
        Where-Object { $_.LastWriteTime -lt $cutoffLogs -and $_.Extension -eq '.log' } |
        ForEach-Object { Remove-Generated $_.FullName }
}

$mb = [math]::Round($script:freed / 1MB, 1)
$mutex.ReleaseMutex()
Write-Host ("Reclaimed {0} MB{1}" -f $mb, $(if ($Full) { " (full clean)" } else { "" }))
