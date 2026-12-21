# Titrate release script.
#
# Builds the release artifacts for `trc`, `pipette` and `titrate_native`,
# copies them to an output directory and writes SHA256SUMS. It never installs
# anything and never signs: the sigstore/cosign commands are printed at the end
# for a human (or CI step with a keyless identity) to run.
#
# Deterministic build environment set by this script:
#   CARGO_INCREMENTAL=0      no incremental cache in the artifacts
#   RUSTFLAGS=...            --remap-path-prefix strips the checkout and home
#                            directory from embedded paths
#   SOURCE_DATE_EPOCH        defaults to 0 for downstream packaging tools
# Cargo is invoked with --locked and --jobs 1, so the dependency set comes from
# Cargo.lock and the build is single-threaded and ordered.
#
# Usage: .\scripts\release.ps1 [-OutDir dist] [-Profile release]

param(
    [string]$OutDir = "dist",
    [string]$Profile = "release"
)

$ErrorActionPreference = "Stop"
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$ProjectRoot = (Resolve-Path (Join-Path $ScriptDir "..")).Path
Set-Location $ProjectRoot

$IsWindowsHost = [System.IO.Path]::DirectorySeparatorChar -eq '\'

# --- Deterministic environment -------------------------------------------------
$env:CARGO_INCREMENTAL = "0"
$env:RUSTFLAGS = "--remap-path-prefix=$ProjectRoot=/source --remap-path-prefix=$env:USERPROFILE=/home"
if (-not $env:SOURCE_DATE_EPOCH) {
    $env:SOURCE_DATE_EPOCH = "0"
}

Write-Host "=== Titrate release build ===" -ForegroundColor Cyan
Write-Host "  root:    $ProjectRoot"
Write-Host "  profile: $Profile"
Write-Host "  output:  $OutDir"
Write-Host "  env:     CARGO_INCREMENTAL=0 SOURCE_DATE_EPOCH=$env:SOURCE_DATE_EPOCH"
Write-Host "  env:     RUSTFLAGS=$env:RUSTFLAGS"

# --- Build --------------------------------------------------------------------
# --locked keeps the dependency set pinned to Cargo.lock; --jobs 1 keeps the
# build order fixed so artifact contents do not depend on scheduling.
& cargo build --profile $Profile --locked --jobs 1 -p trc -p pipette -p titrate_native
if ($LASTEXITCODE -ne 0) {
    throw "cargo build failed with exit code $LASTEXITCODE"
}

# --- Collect artifacts ----------------------------------------------------------
$TargetDir = Join-Path $ProjectRoot "target/$Profile"
$ExeSuffix = if ($IsWindowsHost) { ".exe" } else { "" }
$NativeLib = if ($IsWindowsHost) { "titrate_native.lib" } else { "libtitrate_native.a" }

$Artifacts = @(
    (Join-Path $TargetDir "trc$ExeSuffix"),
    (Join-Path $TargetDir "pipette$ExeSuffix"),
    (Join-Path $TargetDir $NativeLib)
)

foreach ($artifact in $Artifacts) {
    if (-not (Test-Path $artifact)) {
        throw "missing release artifact: $artifact"
    }
}

$OutPath = Join-Path $ProjectRoot $OutDir
New-Item -ItemType Directory -Force -Path $OutPath | Out-Null
foreach ($artifact in $Artifacts) {
    Copy-Item $artifact (Join-Path $OutPath (Split-Path -Leaf $artifact)) -Force
}

# --- Checksums ------------------------------------------------------------------
# Same format as sha256sum: "<lowercase hex>  <file name>".
$Lines = foreach ($artifact in $Artifacts) {
    $name = Split-Path -Leaf $artifact
    $hash = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $OutPath $name)).Hash.ToLowerInvariant()
    "$hash  $name"
}
$SumFile = Join-Path $OutPath "SHA256SUMS"
Set-Content -Path $SumFile -Value $Lines -Encoding ascii

Write-Host "`nArtifacts:" -ForegroundColor Green
$Lines | ForEach-Object { Write-Host "  $_" }
Write-Host "  -> $SumFile"

# --- Signing (printed, not executed) ---------------------------------------------
Write-Host "`nSigning is not performed by this script and cosign is not installed by it." -ForegroundColor Yellow
Write-Host "Install sigstore/cosign yourself, then sign and verify each artifact:" -ForegroundColor Yellow
foreach ($artifact in $Artifacts) {
    $name = Split-Path -Leaf $artifact
    Write-Host "  cosign sign-blob --yes --bundle `"$OutDir/$name.bundle`" `"$OutDir/$name`""
    Write-Host "  cosign verify-blob --bundle `"$OutDir/$name.bundle`" `"$OutDir/$name`""
}
Write-Host "`nPublish $OutDir together with SHA256SUMS and the .bundle signatures." -ForegroundColor Cyan
