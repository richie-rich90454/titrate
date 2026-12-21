<#
.SYNOPSIS
    Continuous benchmark regression gate for the trc Criterion benches.

.DESCRIPTION
    Runs one Criterion bench target, reads the fresh estimates.json files, and
    compares each benchmark's mean against a committed baseline
    (trc/benches/baseline.json by default). A benchmark counts as a regression
    only when BOTH hold:

      * the mean got slower by more than -Threshold percent, and
      * the slowdown is larger than the combined 2-sigma uncertainty of the two
        means (2 * sqrt(se_new^2 + se_base^2)).

    The second condition is what tolerates noise: Criterion already runs many
    samples per benchmark, so its standard error is the right measure of how
    sure the estimate is. A 6% delta whose error bars are 8% wide is reported
    as noisy, not as a failure.

    -UpdateBaseline rewrites the baseline from the current run (entries for
    benchmarks that did not run are preserved). -ReportOnly never fails the
    build: regressions become GitHub warning annotations instead.

    Absolute timings are machine-specific, so a baseline is only meaningful
    when the gate runs on the same class of hardware it was recorded on. Use
    -ReportOnly on shared CI runners.

.PARAMETER Bench
    Cargo bench target name (default: vm_kernels).

.PARAMETER Threshold
    Regression threshold in percent (default: 5).

.PARAMETER BaselineFile
    Baseline JSON path (default: trc/benches/baseline.json).

.PARAMETER CriterionDir
    Criterion output directory (default: target/criterion).

.PARAMETER UpdateBaseline
    Write the measured means into the baseline file instead of comparing.

.PARAMETER ReportOnly
    Never exit non-zero on a regression; emit annotations instead.

.PARAMETER NoRun
    Compare the existing Criterion results (last hour) without running cargo.

.PARAMETER ExtraArgs
    Extra arguments passed to the benchmark after `--` (e.g.
    '--warm-up-time 1 --measurement-time 3').

.EXAMPLE
    .\scripts\bench-gate.ps1
    .\scripts\bench-gate.ps1 -Bench comparison_kernels -ReportOnly
    .\scripts\bench-gate.ps1 -UpdateBaseline
#>
[CmdletBinding()]
param(
    [string]$Bench = 'vm_kernels',
    [double]$Threshold = 5.0,
    [string]$BaselineFile = [System.IO.Path]::Combine((Split-Path -Parent $PSScriptRoot), 'trc', 'benches', 'baseline.json'),
    [string]$CriterionDir = [System.IO.Path]::Combine((Split-Path -Parent $PSScriptRoot), 'target', 'criterion'),
    [switch]$UpdateBaseline,
    [switch]$ReportOnly,
    [switch]$NoRun,
    [string]$ExtraArgs = ''
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Resolve-FromRoot([string]$Path) {
    if ([System.IO.Path]::IsPathRooted($Path)) { return $Path }
    return (Join-Path $root $Path)
}

$BaselineFile = Resolve-FromRoot $BaselineFile
$CriterionDir = Resolve-FromRoot $CriterionDir

function Format-Ns([double]$ns) {
    if ($ns -ge 1e9) { return ('{0:F3} s' -f ($ns / 1e9)) }
    if ($ns -ge 1e6) { return ('{0:F3} ms' -f ($ns / 1e6)) }
    if ($ns -ge 1e3) { return ('{0:F3} us' -f ($ns / 1e3)) }
    return ('{0:F1} ns' -f $ns)
}

# Criterion 0.8 stores `point_estimate` (always ns); older versions used
# `estimate` plus a unit. Read both so an old baseline still loads.
function Get-EstimateValue($Node) {
    if ($null -eq $Node) { return $null }
    $names = @($Node.PSObject.Properties.Name)
    if ($names -contains 'point_estimate') { return [double]$Node.point_estimate }
    if ($names -contains 'estimate') { return [double]$Node.estimate }
    return $null
}

function Read-Baseline([string]$Path) {
    $entries = @{}
    if (-not (Test-Path -LiteralPath $Path)) {
        return @{ Exists = $false; Benchmarks = $entries }
    }
    $raw = Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json
    if ($null -ne $raw.benchmarks) {
        foreach ($prop in $raw.benchmarks.PSObject.Properties) {
            $value = $prop.Value
            $mean = $null
            $se = $null
            if ($null -ne $value.mean_ns) { $mean = [double]$value.mean_ns }
            if ($null -ne $value.std_error_ns) { $se = [double]$value.std_error_ns }
            if ($null -ne $mean -and $mean -gt 0) {
                $entries[$prop.Name] = @{ MeanNs = $mean; StdErrorNs = $se }
            }
        }
    }
    return @{ Exists = $true; Benchmarks = $entries }
}

$runStart = Get-Date
if (-not $NoRun) {
    Write-Host "Running: cargo bench -p trc --bench $Bench -- $ExtraArgs"
    $cargoArgs = @('bench', '-p', 'trc', '--bench', $Bench, '--')
    if (-not [string]::IsNullOrWhiteSpace($ExtraArgs)) {
        $cargoArgs += $ExtraArgs.Split(' ', [System.StringSplitOptions]::RemoveEmptyEntries)
    }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo bench exited with code $LASTEXITCODE"
    }
}

if (-not (Test-Path -LiteralPath $CriterionDir)) {
    throw "Criterion directory not found: $CriterionDir"
}
$criterionDir = (Resolve-Path -LiteralPath $CriterionDir).Path

# Without a run we cannot know which files belong to this target, so accept
# anything written in the last hour; the caller can rerun to get a clean set.
$since = if ($NoRun) { (Get-Date).AddHours(-1) } else { $runStart }

$measured = [ordered]@{}
foreach ($file in (Get-ChildItem -LiteralPath $criterionDir -Recurse -Filter 'estimates.json' -File)) {
    # `base/`, `change/` and saved baselines are not the current result.
    if ($file.Directory.Name -ne 'new') { continue }
    if ($file.LastWriteTime -lt $since) { continue }

    $rel = $file.FullName.Substring($criterionDir.Length).TrimStart('\', '/')
    $parts = $rel -split '[\\/]'
    if ($parts.Count -lt 3) { continue }
    # Drop `new/estimates.json`; keep the group and benchmark directories.
    $key = ($parts[0..($parts.Count - 3)] -join '/')

    $json = Get-Content -LiteralPath $file.FullName -Raw | ConvertFrom-Json
    $mean = Get-EstimateValue $json.mean
    if ($null -eq $mean -or $mean -le 0) { continue }
    $se = $null
    if ($null -ne $json.mean -and $null -ne $json.mean.standard_error) {
        $se = [double]$json.mean.standard_error
    }
    $measured[$key] = @{ MeanNs = $mean; StdErrorNs = $se }
}

if ($measured.Count -eq 0) {
    throw "No Criterion results for '$Bench' were written since $($since.ToString('s')). Run the bench first, or point -CriterionDir at its output."
}

$baseline = Read-Baseline $BaselineFile

if ($UpdateBaseline) {
    $merged = [ordered]@{}
    foreach ($key in ($baseline.Benchmarks.Keys | Sort-Object)) {
        $merged[$key] = $baseline.Benchmarks[$key]
    }
    foreach ($key in $measured.Keys) {
        $merged[$key] = $measured[$key]
    }

    $toolchain = 'unavailable'
    if (Get-Command rustc -ErrorAction SilentlyContinue) {
        $toolchain = (& rustc --version 2>$null | Select-Object -First 1)
    }
    $commit = 'unavailable'
    if (Get-Command git -ErrorAction SilentlyContinue) {
        $line = (& git rev-parse HEAD 2>$null | Select-Object -First 1)
        if (-not [string]::IsNullOrWhiteSpace([string]$line)) { $commit = [string]$line }
    }

    $entries = [ordered]@{}
    foreach ($key in $merged.Keys) {
        $entries[$key] = [ordered]@{
            mean_ns      = [math]::Round($merged[$key].MeanNs, 4)
            std_error_ns = if ($null -eq $merged[$key].StdErrorNs) { $null } else { [math]::Round($merged[$key].StdErrorNs, 4) }
        }
    }
    $doc = [ordered]@{
        generated_at = (Get-Date).ToUniversalTime().ToString('o')
        bench        = $Bench
        commit       = $commit
        toolchain    = $toolchain
        os           = [System.Environment]::OSVersion.VersionString
        benchmarks   = $entries
    }
    $json = $doc | ConvertTo-Json -Depth 6
    $dir = Split-Path -Parent $BaselineFile
    if (-not (Test-Path -LiteralPath $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
    # UTF8 without BOM so every JSON reader accepts the file.
    [System.IO.File]::WriteAllText($BaselineFile, $json + [Environment]::NewLine, (New-Object System.Text.UTF8Encoding $false))
    Write-Host "Baseline updated: $BaselineFile ($($measured.Count) benchmark(s) from '$Bench')"
    exit 0
}

if (-not $baseline.Exists) {
    Write-Warning "Baseline not found at $BaselineFile. Every benchmark is reported as new; run -UpdateBaseline on stable hardware to start gating."
}

$rows = New-Object System.Collections.Generic.List[object]
$regressions = New-Object System.Collections.Generic.List[object]

foreach ($key in ($measured.Keys | Sort-Object)) {
    $now = $measured[$key]
    $row = [ordered]@{
        Benchmark = $key
        NowNs     = $now.MeanNs
        BaseNs    = $null
        DeltaPct  = $null
        Status    = 'new'
    }
    if ($baseline.Benchmarks.ContainsKey($key)) {
        $base = $baseline.Benchmarks[$key]
        $row.BaseNs = $base.MeanNs
        $delta = $now.MeanNs - $base.MeanNs
        $row.DeltaPct = ($delta / $base.MeanNs) * 100.0

        $seNow = if ($null -eq $now.StdErrorNs) { 0.0 } else { $now.StdErrorNs }
        $seBase = if ($null -eq $base.StdErrorNs) { 0.0 } else { $base.StdErrorNs }
        $combined = [math]::Sqrt($seNow * $seNow + $seBase * $seBase)
        $margin = 2.0 * $combined

        if ($delta -gt $margin -and $row.DeltaPct -gt $Threshold) {
            $row.Status = 'regression'
        }
        elseif ($delta -gt $margin -and $row.DeltaPct -gt 0) {
            $row.Status = 'slower (within noise)'
        }
        elseif (-$delta -gt $margin -and $row.DeltaPct -lt -$Threshold) {
            $row.Status = 'improved'
        }
        else {
            $row.Status = 'ok'
        }
    }
    $rows.Add([pscustomobject]$row)
    if ($row.Status -eq 'regression') { $regressions.Add([pscustomobject]$row) }
}

$missing = @($baseline.Benchmarks.Keys | Where-Object { -not $measured.Contains($_) } | Sort-Object)

Write-Host ''
Write-Host ('{0,-55} {1,12} {2,12} {3,9}  {4}' -f 'Benchmark', 'Baseline', 'Now', 'Delta', 'Status')
Write-Host ('{0,-55} {1,12} {2,12} {3,9}  {4}' -f ('-' * 55), ('-' * 12), ('-' * 12), ('-' * 9), ('-' * 18))
foreach ($row in $rows) {
    $deltaText = if ($null -eq $row.DeltaPct) { '-' } else { '{0:+0.0;-0.0;0.0}%' -f $row.DeltaPct }
    $baseText = if ($null -eq $row.BaseNs) { '-' } else { Format-Ns $row.BaseNs }
    Write-Host ('{0,-55} {1,12} {2,12} {3,9}  {4}' -f $row.Benchmark, $baseText, (Format-Ns $row.NowNs), $deltaText, $row.Status)
}
foreach ($key in $missing) {
    Write-Host ('{0,-55} {1,12} {2,12} {3,9}  {4}' -f $key, (Format-Ns $baseline.Benchmarks[$key].MeanNs), '-', '-', 'not measured')
}
Write-Host ''

foreach ($row in $rows) {
    if ($row.Status -eq 'regression') {
        $message = '{0}: {1} -> {2} ({3:+0.0}%) exceeds the {4}% threshold' -f $row.Benchmark, (Format-Ns $row.BaseNs), (Format-Ns $row.NowNs), $row.DeltaPct, $Threshold
        if ($ReportOnly) {
            Write-Host "::warning title=Benchmark regression::${message}"
        }
        else {
            Write-Host "::error title=Benchmark regression::${message}"
        }
    }
    elseif ($row.Status -eq 'slower (within noise)') {
        Write-Host ('::warning title=Benchmark slower but within noise::{0}: {1:+0.0}% (not gated)' -f $row.Benchmark, $row.DeltaPct)
    }
}

if ($regressions.Count -gt 0) {
    if ($ReportOnly) {
        Write-Warning "$($regressions.Count) benchmark(s) regressed by more than $Threshold%; report-only, not failing."
        exit 0
    }
    Write-Host "FAIL: $($regressions.Count) benchmark(s) regressed by more than $Threshold%."
    exit 1
}

Write-Host "No gated regressions (threshold $Threshold%, baseline $BaselineFile)."
exit 0
