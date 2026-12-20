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
# Every public declaration keyed "<file-stem>.<name>" (first file wins). Used by
# the CPython reference section at the bottom of this script.
$allDeclarations = @{}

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

        $declKey = "$numpyModule.$($match.Groups["name"].Value)"
        if (-not $allDeclarations.ContainsKey($declKey)) {
            $allDeclarations[$declKey] = "lib/tt/$relative"
        }
        if ($isNumpySource) {
            if (-not $numpyDeclarations.ContainsKey($declKey)) {
                $numpyDeclarations[$declKey] = "lib/tt/$relative"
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
    "astype"       = "NDArrayDtype.astype"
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
    "dtype"        = "NDArrayDtype.dtype"
    "eig"          = "MatrixDecomp.eig"
    "einsum"       = "Einsum.einsum"
    "empty"        = "NDArray.empty"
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
    "load"         = "NDArrayIO.load"
    "loadtxt"      = "NDArrayIO.loadtxt"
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

# CPython stdlib reference coverage. This is a curated subset: only APIs that
# were actually compared against lib/tt are listed. A listed entry is resolved
# against the declaration index above, so a stale target is reported as missing
# instead of being claimed as covered. It is not a full module-surface audit.
$cpythonOutputPath = Join-Path $workspaceRoot "docs/reference/cpython-coverage.json"

$cpythonEntries = @(
    @{ Module = "math"; Name = "sqrt";      Target = "MathAdvanced.sqrt"; Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "sin";       Target = "MathTrig.sin";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "cos";       Target = "MathTrig.cos";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "tan";       Target = "MathTrig.tan";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "floor";     Target = "Math.floor";        Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "ceil";      Target = "Math.ceil";         Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "pow";       Target = "MathAdvanced.pow";  Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "log";       Target = "MathAdvanced.ln";   Status = "implemented"; Reason = "natural log; MathAdvanced.log takes an explicit base" },
    @{ Module = "math"; Name = "exp";       Target = "MathAdvanced.exp";  Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "fabs";      Target = "Math.fabs";         Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "isclose";   Target = "Math.isclose";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "gcd";       Target = "Math.gcd";          Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "factorial"; Target = "Math.factorial";    Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "isfinite";  Target = "Math.isfinite";     Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "isinf";     Target = "Math.isinf";        Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "isnan";     Target = "Math.isnan";        Status = "implemented"; Reason = "same operation" },
    @{ Module = "math"; Name = "hypot";     Target = "Math.hypot";        Status = "implemented"; Reason = "same operation" },
    @{ Module = "json"; Name = "loads";     Target = "Json.parse";        Status = "partial";     Reason = "returns a JsonValue tree, not native values" },
    @{ Module = "json"; Name = "dumps";     Target = "Json.dumps";        Status = "partial";     Reason = "serializes JsonValue, not arbitrary native values" },
    @{ Module = "json"; Name = "load";      Target = "Json.load";         Status = "implemented"; Reason = "reads a JSON file" },
    @{ Module = "json"; Name = "dump";      Target = "Json.dump";         Status = "implemented"; Reason = "writes a JSON file" },
    @{ Module = "os"; Name = "getcwd";      Target = "Os.getcwd";         Status = "implemented"; Reason = "same operation" },
    @{ Module = "os"; Name = "chdir";       Target = "Os.chdir";          Status = "implemented"; Reason = "same operation" },
    @{ Module = "os"; Name = "mkdir";       Target = "Os.mkdir";          Status = "implemented"; Reason = "returns Result instead of raising" },
    @{ Module = "os"; Name = "makedirs";    Target = "Os.makedirs";       Status = "implemented"; Reason = "returns Result instead of raising" },
    @{ Module = "os"; Name = "remove";      Target = "Os.remove";         Status = "implemented"; Reason = "returns Result instead of raising" },
    @{ Module = "os"; Name = "rename";      Target = "Os.rename";         Status = "implemented"; Reason = "returns Result instead of raising" },
    @{ Module = "os"; Name = "stat";        Target = "Os.stat";           Status = "partial";     Reason = "returns Result<HashMap<string,int>,string>, not os.stat_result" },
    @{ Module = "os"; Name = "environ";     Target = "Os.environMap";     Status = "partial";     Reason = "read-only map; Sys.setEnv sets variables" },
    @{ Module = "os"; Name = "sep";         Target = "Os.separator";      Status = "implemented"; Reason = "path separator" },
    @{ Module = "os"; Name = "linesep";     Target = "Os.linesep";        Status = "implemented"; Reason = "line separator" },
    @{ Module = "sys"; Name = "argv";       Target = "Sys.args";          Status = "implemented"; Reason = "command-line arguments" },
    @{ Module = "sys"; Name = "exit";       Target = "Sys.exit";          Status = "implemented"; Reason = "same operation" },
    @{ Module = "sys"; Name = "platform";   Target = "Sys.platform";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "datetime"; Name = "datetime.now";           Target = "DateTime.now";           Status = "implemented"; Reason = "current local date-time" },
    @{ Module = "datetime"; Name = "datetime.fromtimestamp"; Target = "DateTime.fromTimestamp"; Status = "implemented"; Reason = "seconds since epoch" },
    @{ Module = "datetime"; Name = "datetime.strftime";      Target = "DateTime.strftime";      Status = "implemented"; Reason = "format with a pattern" },
    @{ Module = "datetime"; Name = "datetime.strptime";      Target = "DateTime.strptime";      Status = "implemented"; Reason = "parse with a pattern" }
)

$cpythonModuleOrder = [System.Collections.Generic.List[string]]::new()
$cpythonModuleStats = @{}
$cpythonStatusCounts = [ordered]@{ implemented = 0; partial = 0; missing = 0 }
$cpythonResolved = [System.Collections.Generic.List[object]]::new()

foreach ($entry in $cpythonEntries) {
    $status = $entry.Status
    $file = ""
    $reason = $entry.Reason
    if ([string]::IsNullOrEmpty($entry.Target)) {
        $status = "missing"
        $reason = "no Titrate counterpart located"
    } elseif ($allDeclarations.ContainsKey($entry.Target)) {
        $file = $allDeclarations[$entry.Target]
    } else {
        $status = "missing"
        $reason = "target '$($entry.Target)' has no public declaration under lib/tt"
    }

    if (-not $cpythonModuleStats.ContainsKey($entry.Module)) {
        $cpythonModuleOrder.Add($entry.Module)
        $cpythonModuleStats[$entry.Module] = [ordered]@{
            name = $entry.Module; compared = 0; implemented = 0; partial = 0; missing = 0
        }
    }
    $moduleStat = $cpythonModuleStats[$entry.Module]
    $moduleStat.compared++
    $moduleStat[$status]++
    $cpythonStatusCounts[$status]++

    $cpythonResolved.Add([ordered]@{
        module   = $entry.Module
        name     = $entry.Name
        status   = $status
        target   = $entry.Target
        file     = $file
        reason   = $reason
    })
}

$cpythonModules = [System.Collections.Generic.List[object]]::new()
foreach ($moduleName in $cpythonModuleOrder) {
    $cpythonModules.Add($cpythonModuleStats[$moduleName])
}

$cpythonReport = [ordered]@{
    generated = "scripts/gen-stdlib-coverage.ps1"
    source    = "CPython 3.12 standard library"
    scope     = "Curated subset: only APIs that were actually compared against lib/tt. Not a full module-surface audit."
    summary   = [ordered]@{
        modules     = $cpythonModules.Count
        compared    = $cpythonResolved.Count
        implemented = $cpythonStatusCounts["implemented"]
        partial     = $cpythonStatusCounts["partial"]
        missing     = $cpythonStatusCounts["missing"]
    }
    modules   = $cpythonModules
    entries   = $cpythonResolved
}

$cpythonJson = $cpythonReport | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText(
    $cpythonOutputPath,
    $cpythonJson + "`n",
    [System.Text.UTF8Encoding]::new($false)
)

Write-Host "Wrote $cpythonOutputPath"
Write-Host "  modules:           $($cpythonModules.Count)"
Write-Host "  compared entries:  $($cpythonResolved.Count)"
Write-Host "  implemented:       $($cpythonStatusCounts["implemented"])"
Write-Host "  partial:           $($cpythonStatusCounts["partial"])"
Write-Host "  missing:           $($cpythonStatusCounts["missing"])"

