<#
.SYNOPSIS
    Generate docs/stdlib-coverage.json from the Titrate standard library source.

.DESCRIPTION
    Scans lib/tt/**/*.tr for public fn/class/interface/enum declarations and
    writes a deterministic inventory grouped by domain. Counts are always
    derived from the files found on disk; nothing is hardcoded except the
    directory-to-domain mapping and the reference-list labels from ROADMAP.md
    section 21.

    The report is an inventory only. "implemented" means the declaration is
    present in source. It is not evidence of correctness, tests, backend
    parity, or parity with any reference list.

.EXAMPLE
    pwsh scripts/gen-stdlib-coverage.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$sourceRoot = Join-Path $workspaceRoot "lib/tt"
$outputPath = Join-Path $workspaceRoot "docs/stdlib-coverage.json"

if (-not (Test-Path -LiteralPath $sourceRoot -PathType Container)) {
    throw "Standard library source root not found: $sourceRoot"
}

# Domain order matches ROADMAP.md section 21. Reference strings are copied
# from that table; they are labels, not counts or claims of parity.
$domainConfig = [ordered]@{
    "core-util" = @{
        Name       = "Core/util"
        Reference  = "CPython stdlib modules + Java SE packages"
        Directories = @(
            "algo", "algorithms", "argparse", "assay", "assert", "binary",
            "bundle", "compiler", "config", "contextlib", "copy", "crypto", "crypto2",
            "csv", "dataclass", "debug", "decimal", "docs", "encoding",
            "foundation", "fractions", "hft", "i18n", "json", "lang", "math",
            "packaging", "pprint", "profile", "random", "regex", "secrets",
            "serialization", "string", "test", "text", "textwrap", "time",
            "tooling", "uuid", "xml"
        )
    }
    "collections" = @{
        Name       = "Collections"
        Reference  = "Java Collections Framework + Python collections/itertools/functools"
        Directories = @("bisect", "datastruct", "functools", "heapq", "itertools", "operator", "util")
    }
    "data-science" = @{
        Name       = "Data/science"
        Reference  = "NumPy top-level + pandas-like tabular"
        Directories = @(
            "bio", "calculus", "chem", "data", "datascience", "db", "finance", "geom",
            "linalg", "materials", "nlp", "numeric", "physics", "sigproc",
            "sim", "statistics", "units"
        )
    }
    "network-async" = @{
        Name       = "Network/async"
        Reference  = "Python http/urllib/asyncio/selectors + java.net"
        Directories = @("async", "concurrent", "html", "mail", "net")
    }
    "system-os" = @{
        Name       = "System/OS"
        Reference  = "Python os/sys/subprocess/logging + java.nio"
        Directories = @(
            "compression", "ffi", "file", "io", "logging", "os", "platform", "security",
            "subprocess", "sys", "tempfile"
        )
    }
    "graphics" = @{
        Name       = "Graphics"
        Reference  = "raylib/SDL-style surface"
        Directories = @("graphics", "image", "ui")
    }
    "audio" = @{
        Name       = "Audio"
        Reference  = "WebAudio/SDL_mixer-style surface"
        Directories = @("audio")
    }
    "ml" = @{
        Name       = "ML"
        Reference  = "scikit-learn estimator API + tensor/autograd surface"
        Directories = @("ml")
    }
}

$directoryToDomain = @{}
foreach ($id in $domainConfig.Keys) {
    foreach ($directory in $domainConfig[$id].Directories) {
        if ($directoryToDomain.ContainsKey($directory)) {
            throw "Directory '$directory' is mapped to both '$($directoryToDomain[$directory])' and '$id'."
        }
        $directoryToDomain[$directory] = $id
    }
}

$relativePaths = [System.Collections.Generic.List[string]]::new()
$fileByRelative = @{}
foreach ($file in Get-ChildItem -LiteralPath $sourceRoot -Filter "*.tr" -File -Recurse) {
    $relative = $file.FullName.Substring($sourceRoot.Length + 1).Replace("\", "/")
    $relativePaths.Add($relative)
    $fileByRelative[$relative] = $file
}
$relativePaths.Sort([System.StringComparer]::Ordinal)
$files = @($relativePaths | ForEach-Object { $fileByRelative[$_] })

$stats = @{}
foreach ($id in $domainConfig.Keys) {
    $stats[$id] = @{
        ModuleCount = 0
        Apis        = [System.Collections.Generic.List[object]]::new()
    }
}

$declaration = [regex]'^\s*public\s+(?<kind>fn|class|interface|enum)\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'
$totalApis = 0

# NumPy reference resolution only looks at math/ and ml/. Declarations are keyed
# "<file-stem>.<name>" so Math.sqrt and MathAdvanced.sqrt stay distinct.
$numpySourceDirectories = @("math", "ml")
$numpyDeclarations = @{}

foreach ($file in $files) {
    $relative = $file.FullName.Substring($sourceRoot.Length + 1).Replace("\", "/")
    $directory = $relative.Split("/")[0]
    if (-not $directoryToDomain.ContainsKey($directory)) {
        throw "No domain mapping for directory '$directory' (from $relative). Update the mapping in this script."
    }
    $domainId = $directoryToDomain[$directory]
    $stats[$domainId].ModuleCount++

    $moduleName = "tt::" + $relative.Substring(0, $relative.Length - 3).Replace("/", "::")
    $numpyModule = [System.IO.Path]::GetFileNameWithoutExtension($relative)
    $isNumpySource = $numpySourceDirectories -contains $directory
    $lineNumber = 0
    foreach ($line in [System.IO.File]::ReadLines($file.FullName)) {
        $lineNumber++
        $match = $declaration.Match($line)
        if (-not $match.Success) { continue }

        if ($isNumpySource) {
            $numpyKey = "$numpyModule.$($match.Groups["name"].Value)"
            if (-not $numpyDeclarations.ContainsKey($numpyKey)) {
                $numpyDeclarations[$numpyKey] = "lib/tt/$relative"
            }
        }

        $api = [ordered]@{
            name         = $match.Groups["name"].Value
            kind         = $match.Groups["kind"].Value
            module       = $moduleName
            source       = "lib/tt/$relative"
            line         = $lineNumber
            status       = "implemented"
            referenceList = $domainConfig[$domainId].Reference
        }
        $stats[$domainId].Apis.Add($api)
        $totalApis++
    }
}

$domainReports = [System.Collections.Generic.List[object]]::new()
foreach ($id in $domainConfig.Keys) {
    $config = $domainConfig[$id]
    $domainReports.Add([ordered]@{
        id           = $id
        name         = $config.Name
        referenceList = $config.Reference
        moduleCount  = $stats[$id].ModuleCount
        apiCount     = $stats[$id].Apis.Count
        apis         = $stats[$id].Apis
    })
}

$report = [ordered]@{
    schemaVersion = 1
    generator     = "scripts/gen-stdlib-coverage.ps1"
    sourceRoot    = "lib/tt"
    disclaimer    = "Source-derived inventory of public declarations under lib/tt. Status 'implemented' means a declaration exists in source; it is not evidence of behavioral correctness, test coverage, cross-backend parity, or parity with any reference list. No Java, Python, or NumPy parity is claimed."
    totals        = [ordered]@{
        modules = $files.Count
        apis    = $totalApis
    }
    domains       = $domainReports
}

$json = $report | ConvertTo-Json -Depth 8
[System.IO.File]::WriteAllText(
    $outputPath,
    $json + "`n",
    [System.Text.UTF8Encoding]::new($false)
)

Write-Host "Wrote $outputPath"
Write-Host "  modules: $($files.Count)"
Write-Host "  apis:    $totalApis"
foreach ($id in $domainConfig.Keys) {
    Write-Host ("  {0,-14} modules={1,-4} apis={2}" -f $id, $stats[$id].ModuleCount, $stats[$id].Apis.Count)
}

# NumPy top-level reference coverage (PLAN.md Phase E). Separate output file so
# the general inventory schema above stays unchanged.
$numpyReferencePath = Join-Path $workspaceRoot "docs/numpy-top-level.json"
$numpyOutputPath = Join-Path $workspaceRoot "docs/numpy-coverage.json"

# Deterministic alias table: NumPy top-level name = "<file-stem>.<declaration>".
# A target must be a public declaration under lib/tt/math or lib/tt/ml.
# Names absent from this table are reported as "missing" with reason
# "no Titrate counterpart"; they are never silently excluded.
$numpyAlias = @{
    "abs"          = "Math.abs"
    "add"          = "NDArrayUfuncs.add"
    "all"          = "NDArrayReduce.all"
    "any"          = "NDArrayReduce.any"
    "arange"       = "NDArrayGen.arange"
    "arccos"       = "MathTrig.acos"
    "arcsin"       = "MathTrig.asin"
    "arctan"       = "MathTrig.atan"
    "arctan2"      = "MathTrig.atan2"
    "argmax"       = "NDArrayReduce.argMax"
    "argmin"       = "NDArrayReduce.argMin"
    "argsort"      = "NDArraySort.argsort"
    "array"        = "NDArray.fromData"
    "cbrt"         = "MathAdvanced.cbrt"
    "ceil"         = "Math.ceil"
    "clip"         = "NDArraySlice.clip"
    "concatenate"  = "NDArraySlice.concat"
    "cos"          = "MathTrig.cos"
    "cosh"         = "MathTrig.cosh"
    "cross"        = "MatrixOps.cross"
    "cumprod"      = "NDArrayReduce.cumprod"
    "cumsum"       = "NDArrayReduce.cumsum"
    "det"          = "MatrixProps.determinant"
    "diag"         = "MatrixOps.diagFromList"
    "diff"         = "NDArrayReduce.diff"
    "divide"       = "NDArrayUfuncs.divide"
    "dot"          = "NDArrayLinalg.dot"
    "eig"          = "MatrixDecomp.eig"
    "einsum"       = "Einsum.einsum"
    "exp"          = "MathAdvanced.exp"
    "exp2"         = "Math.exp2"
    "expm1"        = "MathAdvanced.expm1"
    "eye"          = "Matrix.identity"
    "fft"          = "FFT.fft"
    "fftfreq"      = "FFT.fftfreq"
    "floor"        = "Math.floor"
    "fmod"         = "Math.fmod"
    "full"         = "NDArray.filled"
    "hypot"        = "Math.hypot"
    "identity"     = "Matrix.identity"
    "ifft"         = "FFT.ifft"
    "intersect1d"  = "SearchSort.intersect1d"
    "inv"          = "MatrixDecomp.inverse"
    "isclose"      = "Math.isclose"
    "isfinite"     = "Math.isfinite"
    "isinf"        = "Math.isinf"
    "isnan"        = "Math.isnan"
    "kron"         = "MatrixDecomp.kron"
    "linspace"     = "NDArrayGen.linspace"
    "log"          = "MathAdvanced.ln"
    "log10"        = "MathAdvanced.log10"
    "log1p"        = "MathAdvanced.log1p"
    "log2"         = "MathAdvanced.log2"
    "logspace"     = "NDArrayGen.logspace"
    "matmul"       = "NDArrayLinalg.matmul"
    "max"          = "NDArrayReduce.max"
    "maximum"      = "NDArrayMath.ndMaximum"
    "mean"         = "NDArrayReduce.mean"
    "median"       = "NDArrayReduce.ndMedian"
    "meshgrid"     = "NDArrayGen.meshgrid"
    "min"          = "NDArrayReduce.min"
    "minimum"      = "NDArrayMath.ndMinimum"
    "mod"          = "NDArrayMath.ndMod"
    "multiply"     = "NDArrayUfuncs.multiply"
    "negative"     = "NDArrayMath.ndNegative"
    "nonzero"      = "NDArraySort.nonzero"
    "norm"         = "NDArrayMath.norm"
    "ones"         = "NDArray.ones"
    "pad"          = "NDArrayManip.ndPad"
    "power"        = "NDArrayMath.ndPower"
    "prod"         = "NDArrayStats.prod"
    "qr"           = "MatrixDecomp.qrDecompose"
    "random"       = "Math.random"
    "randint"      = "RandomExt2.lcgInt"
    "reciprocal"   = "NDArrayMath.ndReciprocal"
    "remainder"    = "Math.remainder"
    "repeat"       = "NDArrayShape.repeat"
    "reshape"      = "NDArray.reshape"
    "roll"         = "NDArrayManip.ndRoll"
    "rot90"        = "Manipulation.rot90"
    "round"        = "Math.round"
    "searchsorted" = "NDArrayAnalysis.searchsorted"
    "setdiff1d"    = "SearchSort.setdiff1d"
    "sign"         = "Math.sign"
    "sin"          = "MathTrig.sin"
    "sinh"         = "MathTrig.sinh"
    "solve"        = "MatrixDecomp.solve"
    "sort"         = "NDArraySort.sort"
    "sqrt"         = "MathAdvanced.sqrt"
    "square"       = "NDArrayMath.ndSquare"
    "squeeze"      = "NDArrayShape.squeeze"
    "stack"        = "NDArraySlice.stack"
    "std"          = "NDArrayReduce.stddev"
    "subtract"     = "NDArrayUfuncs.subtract"
    "sum"          = "NDArrayReduce.sum"
    "svd"          = "MatrixDecomp.svd"
    "take"         = "NDArrayIndexing.take"
    "tan"          = "MathTrig.tan"
    "tanh"         = "MathTrig.tanh"
    "trace"        = "NDArrayLinalg.trace"
    "transpose"    = "NDArray.transpose"
    "trunc"        = "Math.trunc"
    "union1d"      = "SearchSort.union1d"
    "unique"       = "NDArraySort.unique"
    "var"          = "NDArrayReduce.variance"
    "where"        = "NDArrayIndexing.where"
    "zeros"        = "NDArray.zeros"
}

$numpyData = Get-Content -LiteralPath $numpyReferencePath -Raw | ConvertFrom-Json
$numpyEntries = [System.Collections.Generic.List[object]]::new()
$numpyStatusCounts = [ordered]@{ implemented = 0; partial = 0; missing = 0 }

foreach ($entry in $numpyData.entries) {
    $name = $entry.name
    $target = ""
    if ($numpyAlias.ContainsKey($name)) {
        $target = $numpyAlias[$name]
        if ($numpyDeclarations.ContainsKey($target)) {
            $status = "implemented"
            $file = $numpyDeclarations[$target]
            $reason = "alias: $name represented by Titrate declaration $target"
        } else {
            $status = "missing"
            $file = ""
            $reason = "no public declaration '$target' under lib/tt/math or lib/tt/ml"
        }
    } else {
        $status = "missing"
        $file = ""
        $reason = "no Titrate counterpart"
    }
    $numpyStatusCounts[$status]++
    $numpyEntries.Add([ordered]@{
        name     = $name
        category = $entry.category
        status   = $status
        target   = $target
        file     = $file
        reason   = $reason
    })
}

$numpyReport = [ordered]@{
    generated      = "scripts/gen-stdlib-coverage.ps1"
    reference_list = [ordered]@{
        source = $numpyData.source
        file   = "docs/numpy-top-level.json"
        count  = @($numpyData.entries).Count
    }
    summary        = [ordered]@{
        total       = $numpyEntries.Count
        implemented = $numpyStatusCounts["implemented"]
        partial     = $numpyStatusCounts["partial"]
        missing     = $numpyStatusCounts["missing"]
    }
    entries        = $numpyEntries
}

$numpyJson = $numpyReport | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText(
    $numpyOutputPath,
    $numpyJson + "`n",
    [System.Text.UTF8Encoding]::new($false)
)

Write-Host "Wrote $numpyOutputPath"
Write-Host "  reference entries: $($numpyEntries.Count)"
Write-Host "  implemented:       $($numpyStatusCounts["implemented"])"
Write-Host "  partial:           $($numpyStatusCounts["partial"])"
Write-Host "  missing:           $($numpyStatusCounts["missing"])"

