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
            "bio", "calculus", "chem", "data", "dataframe", "datascience", "db", "finance", "geom",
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
        Directories = @("autodiff", "ml")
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
# the CPython reference section at the bottom of this script. Ordinal comparison:
# the default PowerShell hashtable is case-insensitive, which would merge
# same-named declarations that differ only in case (Functools.totalOrdering vs
# Functools.TotalOrdering) and attribute them to the wrong file.
$allDeclarations = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::Ordinal)
# Same declarations keyed "<relative-path>.<name>", so a CPython entry can pin
# the exact module when two files share a stem (lang/Subprocess.tr and
# subprocess/Subprocess.tr both declare Popen).
$pathDeclarations = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::Ordinal)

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
        $pathKey = "$relative.$($match.Groups["name"].Value)"
        if (-not $pathDeclarations.ContainsKey($pathKey)) {
            $pathDeclarations[$pathKey] = "lib/tt/$relative"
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
    @{ Module = "json"; Name = "loads";     Target = "Json.loadsNative";  Status = "implemented"; Reason = "returns native values (HashMap/ArrayList/string/bool/int or double/null); Json.parse keeps the JsonValue tree" },
    @{ Module = "json"; Name = "dumps";     Target = "Json.dumpsNative";  Status = "implemented"; Reason = "encodes native HashMap/ArrayList/string/bool/int/long/double/null; Json.dumps keeps the JsonValue form" },
    @{ Module = "json"; Name = "load";      Target = "Json.load";         Status = "implemented"; Reason = "reads a JSON file" },
    @{ Module = "json"; Name = "dump";      Target = "Json.dump";         Status = "implemented"; Reason = "writes a JSON file" },
    @{ Module = "os"; Name = "getcwd";      Target = "Os.getcwd";         Status = "implemented"; Reason = "same operation" },
    @{ Module = "os"; Name = "chdir";       Target = "Os.chdir";          Status = "implemented"; Reason = "same operation" },
    @{ Module = "os"; Name = "mkdir";       Target = "Os.mkdir";          Status = "implemented"; Reason = "returns Result instead of raising" },
    @{ Module = "os"; Name = "makedirs";    Target = "Os.makedirs";       Status = "implemented"; Reason = "returns Result instead of raising" },
    @{ Module = "os"; Name = "remove";      Target = "Os.remove";         Status = "implemented"; Reason = "returns Result instead of raising" },
    @{ Module = "os"; Name = "rename";      Target = "Os.rename";         Status = "implemented"; Reason = "returns Result instead of raising" },
    @{ Module = "os"; Name = "stat";        Target = "Os.stat";           Status = "implemented"; Reason = "stat_result-shaped map from the Fs_stat native: mode/uid/gid/size/atime/mtime/ctime/ino/dev/nlink (epoch seconds) plus isFile/isDir/isSymlink; Windows maps uid/gid/ino/dev to 0, nlink to 1, mode to file-type bits plus a readonly-derived permission and ctime to the creation time" },
    @{ Module = "os"; Name = "environ";     Target = "EnvironView.EnvironView"; Status = "implemented"; Reason = "live read-through mapping: get/keys/items read the process environment each call and set/unset write it; string values only (no os.environb)" },
    @{ Module = "os"; Name = "sep";         Target = "Os.separator";      Status = "implemented"; Reason = "path separator" },
    @{ Module = "os"; Name = "linesep";     Target = "Os.linesep";        Status = "implemented"; Reason = "line separator" },
    @{ Module = "sys"; Name = "argv";       Target = "Sys.args";          Status = "implemented"; Reason = "command-line arguments" },
    @{ Module = "sys"; Name = "exit";       Target = "Sys.exit";          Status = "implemented"; Reason = "same operation" },
    @{ Module = "sys"; Name = "platform";   Target = "Sys.platform";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "datetime"; Name = "datetime.now";           Target = "DateTime.now";           Status = "implemented"; Reason = "current local date-time" },
    @{ Module = "datetime"; Name = "datetime.fromtimestamp"; Target = "DateTime.fromTimestamp"; Status = "implemented"; Reason = "seconds since epoch" },
    @{ Module = "datetime"; Name = "datetime.strftime";      Target = "DateTime.strftime";      Status = "implemented"; Reason = "format with a pattern" },
    @{ Module = "datetime"; Name = "datetime.strptime";      Target = "DateTime.strptime";      Status = "implemented"; Reason = "parse with a pattern" },
    @{ Module = "string"; Name = "capwords";                 Target = "StringUtils.capwords";        Status = "implemented"; Reason = "same operation" },
    @{ Module = "string"; Name = "Template";                 Target = "StringUtils.Template";        Status = "implemented"; Reason = "template substitution class" },
    @{ Module = "string"; Name = "Template.substitute";      Target = "StringUtils.substitute";      Status = "implemented"; Reason = "raises KeyError on missing keys" },
    @{ Module = "string"; Name = "Template.safe_substitute"; Target = "StringUtils.safeSubstitute";  Status = "implemented"; Reason = "leaves missing placeholders unchanged" },
    @{ Module = "string"; Name = "ascii_letters";            Target = "StringUtils.asciiLetters";    Status = "implemented"; Reason = "same constant" },
    @{ Module = "string"; Name = "digits";                   Target = "StringUtils.digits";          Status = "implemented"; Reason = "same constant" },
    @{ Module = "string"; Name = "punctuation";              Target = "StringUtils.punctuation";     Status = "implemented"; Reason = "same constant" },
    @{ Module = "string"; Name = "Formatter";                Target = "StringUtils.Formatter";       Status = "partial";     Reason = "positional, numbered and named fields, !s/!r/!a conversions, and s/d/x/X/o/b/f/%/e/g specs with fill/align/sign/width/precision/comma; no attribute/index field access ({obj.attr}, {seq[0]}) or nested fields in a spec" },
    @{ Module = "collections"; Name = "Counter";             Target = "Counter.Counter";            Status = "implemented"; Reason = "same container" },
    @{ Module = "collections"; Name = "Counter.most_common"; Target = "Counter.mostCommon";         Status = "implemented"; Reason = "same operation" },
    @{ Module = "collections"; Name = "Counter.elements";    Target = "Counter.elements";           Status = "implemented"; Reason = "same operation" },
    @{ Module = "collections"; Name = "Counter.subtract";    Target = "Counter.subtract";           Status = "implemented"; Reason = "same operation" },
    @{ Module = "collections"; Name = "Counter.total";       Target = "Counter.total";              Status = "implemented"; Reason = "same operation" },
    @{ Module = "collections"; Name = "defaultdict";         Target = "defaultdict.defaultdict";    Status = "implemented"; Reason = "same container" },
    @{ Module = "collections"; Name = "defaultdict.get";     Target = "defaultdict.get";            Status = "implemented"; Reason = "dict.get semantics: no factory call and no insertion; get(key, default) overload" },
    @{ Module = "collections"; Name = "OrderedDict";         Target = "OrderedDict.OrderedDict";     Status = "implemented"; Reason = "same container" },
    @{ Module = "collections"; Name = "OrderedDict.move_to_end"; Target = "OrderedDict.moveToEnd";   Status = "implemented"; Reason = "same operation" },
    @{ Module = "collections"; Name = "OrderedDict.popitem"; Target = "OrderedDict.popItem";        Status = "implemented"; Reason = "same operation" },
    @{ Module = "collections"; Name = "deque";               Target = "Deque.Deque";                Status = "implemented"; Reason = "same container" },
    @{ Module = "collections"; Name = "deque.appendleft";    Target = "Deque.pushLeft";             Status = "implemented"; Reason = "same operation, named pushLeft" },
    @{ Module = "collections"; Name = "deque.popleft";       Target = "Deque.popLeft";              Status = "implemented"; Reason = "same operation" },
    @{ Module = "collections"; Name = "namedtuple";          Target = "namedTuple.namedTuple";      Status = "implemented"; Reason = "same container" },
    @{ Module = "collections"; Name = "namedtuple._replace"; Target = "namedTuple.replace";         Status = "implemented"; Reason = "same operation, named replace" },
    @{ Module = "collections"; Name = "ChainMap";            Target = "ChainMap.ChainMap";          Status = "implemented"; Reason = "same container" },
    @{ Module = "collections"; Name = "ChainMap.new_child";  Target = "ChainMap.newChild";          Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "chain";                 Target = "ItertoolsSeq.chain";         Status = "implemented"; Reason = "no varargs: chain takes one ArrayList of iterables (chain([a, b]) for chain(a, b)); same concatenation order" },
    @{ Module = "itertools"; Name = "accumulate";            Target = "ItertoolsSeq.accumulateSum"; Status = "implemented"; Reason = "integer addition default; the two-argument accumulate covers other types" },
    @{ Module = "itertools"; Name = "combinations";          Target = "Itertools.combinations";     Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "combinations_with_replacement"; Target = "Itertools.combinationsWithReplacement"; Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "permutations";          Target = "Itertools.permutationsAll";  Status = "implemented"; Reason = "one-argument overload defaults r to the sequence length" },
    @{ Module = "itertools"; Name = "product";               Target = "Itertools.productAll";       Status = "implemented"; Reason = "no varargs: productAll takes an ArrayList of iterables plus repeat (product(*pools, repeat=n)); Itertools.product keeps the two-iterable form" },
    @{ Module = "itertools"; Name = "islice";                Target = "ItertoolsSeq.islice";        Status = "implemented"; Reason = "same operation with explicit step" },
    @{ Module = "itertools"; Name = "repeat";                Target = "ItertoolsSeq.repeatForever"; Status = "implemented"; Reason = "endless lazy Iterator; the counted repeat stays available" },
    @{ Module = "itertools"; Name = "cycle";                 Target = "ItertoolsSeq.cycleForever";  Status = "implemented"; Reason = "endless lazy Iterator; the counted cycle stays available" },
    @{ Module = "itertools"; Name = "zip_longest";           Target = "ItertoolsSeq.zipLongest";    Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "starmap";               Target = "ItertoolsSeq.starmap";       Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "compress";              Target = "ItertoolsSeq.compress";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "filterfalse";           Target = "ItertoolsSeq.filterFalse";   Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "dropwhile";            Target = "ItertoolsSeq.dropWhile";     Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "takewhile";            Target = "ItertoolsSeq.takeWhile";     Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "groupby";               Target = "ItertoolsSeq.groupbyLazy";   Status = "implemented"; Reason = "lazy iterator of [key, group-iterator] pairs like CPython; the eager groupby keeps ArrayList groups" },
    @{ Module = "itertools"; Name = "pairwise";              Target = "ItertoolsSeq.pairwise";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "itertools"; Name = "tee";                   Target = "ItertoolsSeq.teeIterators";  Status = "implemented"; Reason = "independent lazy iterators sharing one source and buffer; tee keeps the materialized form" },
    @{ Module = "functools"; Name = "reduce";                Target = "Functools.reduceFunc";       Status = "implemented"; Reason = "CPython argument order in reduceFunc; reduce keeps (iterable, function)" },
    @{ Module = "functools"; Name = "partial";               Target = "Functools.partial";          Status = "implemented"; Reason = "same operation" },
    @{ Module = "functools"; Name = "cache";                 Target = "Functools.cache";            Status = "implemented"; Reason = "unbounded memoization" },
    @{ Module = "functools"; Name = "lru_cache";             Target = "Functools.lruCache";         Status = "implemented"; Reason = "capacity-bounded memoization" },
    @{ Module = "functools"; Name = "cmp_to_key";            Target = "Functools.cmpToKey";         Status = "implemented"; Reason = "returns a key function that wraps each value in a CmpKey comparing through the comparator" },
    @{ Module = "functools"; Name = "total_ordering";        Target = "Functools.totalOrderingInstance"; Status = "implemented"; Reason = "Class_addMethod injects derived lt/le/gt/ge/eq/ne closures into an instance's method map from compareTo; it patches one instance (a class is not a runtime value) instead of decorating the class, and TotalOrdering<T> remains the explicit wrapper form" },
    @{ Module = "functools"; Name = "wraps";                 Target = "FnMeta.wraps";              Status = "implemented"; Reason = "side-table registry keyed by the function value: wraps copies the wrapped function's FnMetaInfo (name/doc/moduleName) onto the wrapper and wrapperInfo reads it back; metadata is supplied through registerFnMeta because function values expose no intrinsic __name__/__doc__; round-trips on the bytecode VM (closure identity), not the tree-walking interpreter" },
    @{ Module = "functools"; Name = "singledispatch";        Target = "Functools.singledispatch";   Status = "implemented"; Reason = "type-name dispatch registry" },
    @{ Module = "functools"; Name = "cached_property";       Target = "Functools.cachedProperty";   Status = "implemented"; Reason = "computes once and caches" },
    @{ Module = "re"; Name = "compile";                      Target = "Regex.Regex";               Status = "implemented"; Reason = "new Regex(pattern) constructs a pattern object" },
    @{ Module = "re"; Name = "match";                        Target = "Regex.matchAtStart";        Status = "implemented"; Reason = "Match at offset 0, or null; Regex.match keeps the bool form" },
    @{ Module = "re"; Name = "search";                       Target = "Regex.find";                Status = "implemented"; Reason = "finds the first match anywhere" },
    @{ Module = "re"; Name = "fullmatch";                    Target = "Regex.fullmatch";           Status = "implemented"; Reason = "same operation" },
    @{ Module = "re"; Name = "findall";                      Target = "Regex.findAllStrings";      Status = "implemented"; Reason = "matched text of every match; findAll keeps the Match objects" },
    @{ Module = "re"; Name = "finditer";                     Target = "Regex.finditer";            Status = "implemented"; Reason = "same operation" },
    @{ Module = "re"; Name = "sub";                          Target = "Regex.replaceAll";          Status = "implemented"; Reason = "same operation, named replaceAll" },
    @{ Module = "re"; Name = "subn";                         Target = "Regex.subn";                Status = "implemented"; Reason = "returns Pair<string,int>" },
    @{ Module = "re"; Name = "split";                        Target = "Regex.split";               Status = "implemented"; Reason = "same operation" },
    @{ Module = "re"; Name = "escape";                       Target = "Regex.escape";              Status = "implemented"; Reason = "same operation" },
    @{ Module = "re"; Name = "Match.group";                  Target = "Match.group";               Status = "implemented"; Reason = "same operation" },
    @{ Module = "re"; Name = "Match.span";                   Target = "Match.span";                Status = "implemented"; Reason = "same operation" },
    @{ Module = "pathlib"; Name = "Path";                    Target = "Path.Path";                 Status = "implemented"; Reason = "same type" },
    @{ Module = "pathlib"; Name = "Path.exists";             Target = "Path.exists";               Status = "implemented"; Reason = "same operation" },
    @{ Module = "pathlib"; Name = "Path.is_file";            Target = "Path.isFile";               Status = "implemented"; Reason = "same operation" },
    @{ Module = "pathlib"; Name = "Path.is_dir";             Target = "Path.isDir";                Status = "implemented"; Reason = "same operation" },
    @{ Module = "pathlib"; Name = "Path.name";               Target = "Path.fileName";             Status = "implemented"; Reason = "same operation, named fileName" },
    @{ Module = "pathlib"; Name = "Path.parent";             Target = "Path.parentPath";           Status = "implemented"; Reason = "Path-returning variant; parent() keeps the string form" },
    @{ Module = "pathlib"; Name = "Path.parents";            Target = "Path.parentsPath";          Status = "implemented"; Reason = "sequence of Path, nearest first" },
    @{ Module = "pathlib"; Name = "Path.stem";               Target = "Path.stem";                 Status = "implemented"; Reason = "same operation" },
    @{ Module = "pathlib"; Name = "Path.suffix";             Target = "Path.suffix";               Status = "implemented"; Reason = "includes the leading dot; extension() keeps the bare form" },
    @{ Module = "pathlib"; Name = "Path.suffixes";           Target = "Path.suffixes";             Status = "implemented"; Reason = "same operation" },
    @{ Module = "pathlib"; Name = "Path.with_suffix";        Target = "Path.withSuffix";           Status = "implemented"; Reason = "same operation" },
    @{ Module = "pathlib"; Name = "Path.read_text";          Target = "Path.readText";             Status = "implemented"; Reason = "same operation" },
    @{ Module = "pathlib"; Name = "Path.write_text";         Target = "Path.writeText";            Status = "implemented"; Reason = "same operation" },
    @{ Module = "pathlib"; Name = "Path.mkdir";              Target = "Path.mkdir";                Status = "implemented"; Reason = "mkdir() plus a mkdir(parents, existOk) overload" },
    @{ Module = "pathlib"; Name = "Path.rename";             Target = "Path.renameTo";             Status = "implemented"; Reason = "returns the new Path" },
    @{ Module = "pathlib"; Name = "Path.resolve";            Target = "Path.canonicalPath";        Status = "implemented"; Reason = "resolves against the working directory; no strict mode" },
    @{ Module = "pathlib"; Name = "Path.glob";               Target = "Path.glob";                  Status = "implemented"; Reason = "pattern matching bound to this path" },
    @{ Module = "pathlib"; Name = "Path.iterdir";            Target = "Path.iterdirIterator";       Status = "implemented"; Reason = "lazy Iterator<Path>; iterdir keeps the eager list" },
    @{ Module = "pathlib"; Name = "Path.unlink";             Target = "Path.unlink";               Status = "implemented"; Reason = "same operation" },
    @{ Module = "time"; Name = "time";                       Target = "Time.epochSeconds";         Status = "implemented"; Reason = "float seconds since the epoch" },
    @{ Module = "time"; Name = "sleep";                      Target = "Time.sleepSeconds";         Status = "implemented"; Reason = "sleepSeconds takes seconds; sleep(ms) keeps the millisecond form" },
    @{ Module = "time"; Name = "monotonic";                  Target = "Time.monotonic";            Status = "implemented"; Reason = "same operation" },
    @{ Module = "time"; Name = "perf_counter";               Target = "Time.perfCounter";          Status = "implemented"; Reason = "same operation" },
    @{ Module = "time"; Name = "process_time";               Target = "Time.processTime";          Status = "implemented"; Reason = "process CPU time in seconds" },
    @{ Module = "time"; Name = "strftime";                   Target = "DateTime.strftime";         Status = "implemented"; Reason = "format with a pattern" },
    @{ Module = "time"; Name = "localtime";                  Target = "Time.localtime";            Status = "implemented"; Reason = "struct_time fields; tm_isdst is 0 because no DST flag is exposed" },
    @{ Module = "random"; Name = "random";                   Target = "Random.random";             Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "seed";                     Target = "Random.seed";               Status = "implemented"; Reason = "reseed the module-level RNG" },
    @{ Module = "random"; Name = "uniform";                  Target = "Random.uniform";            Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "randint";                  Target = "Random.randint";            Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "choice";                   Target = "Random.choice";             Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "shuffle";                  Target = "Random.shuffle";            Status = "implemented"; Reason = "generic over the element type" },
    @{ Module = "random"; Name = "sample";                   Target = "Random.sample";             Status = "implemented"; Reason = "generic over the element type" },
    @{ Module = "random"; Name = "choices";                  Target = "Random.choices";            Status = "implemented"; Reason = "generic over the element type" },
    @{ Module = "random"; Name = "gauss";                    Target = "Random.normalvariate";      Status = "implemented"; Reason = "same normal distribution" },
    @{ Module = "random"; Name = "getstate";                 Target = "Random.getstate";           Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "setstate";                 Target = "Random.setstate";           Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "triangular";               Target = "Random.triangular";         Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "betavariate";              Target = "Random.betavariate";        Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "expovariate";              Target = "Random.expovariate";        Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "gammavariate";             Target = "Random.gammavariate";       Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "lognormvariate";           Target = "Random.lognormvariate";     Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "normalvariate";            Target = "Random.normalvariate";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "vonmisesvariate";          Target = "Random.vonmisesvariate";    Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "paretovariate";            Target = "Random.paretovariate";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "random"; Name = "weibullvariate";           Target = "Random.weibullvariate";     Status = "implemented"; Reason = "same operation" },
    @{ Module = "subprocess"; Name = "run";                  Target = "Subprocess.runResult";      Status = "implemented"; Reason = "SubprocessResult carries stdout and the exit code (stderr is empty: no native captures it); run keeps the exit-code form" },
    @{ Module = "subprocess"; Name = "call";                 Target = "Subprocess.run";            Status = "implemented"; Reason = "same exit-code return" },
    @{ Module = "subprocess"; Name = "check_output";         Target = "Subprocess.checkOutput";    Status = "implemented"; Reason = "same operation" },
    @{ Module = "subprocess"; Name = "check_call";           Target = "Subprocess.checkCall";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "subprocess"; Name = "Popen";                Target = "Subprocess.Popen";          Status = "implemented"; File = "subprocess/Subprocess.tr"; Reason = "tt::subprocess::Subprocess.Popen is a live handle: pid, poll/pollOptional, wait/waitStatus, kill/terminate, stdin writes, stdout/stderr readers, selectable PIPE/DEVNULL/INHERIT stdio, cwd, and env entries merged into the inherited environment; the ExitStatus object follows CPython's returncode convention (negative signal on Unix, unsigned 32-bit Windows code) while kill/terminate keep the documented -9/-15 returnCode" },
    @{ Module = "subprocess"; Name = "PIPE";                 Target = "Subprocess.PIPE";           Status = "implemented"; Reason = "constant matches CPython's -1 sentinel; Popen uses it as the default (capture) mode for stdin/stdout/stderr" },
    @{ Module = "subprocess"; Name = "DEVNULL";              Target = "Subprocess.DEVNULL";        Status = "implemented"; Reason = "constant matches CPython's -3 sentinel; Popen.setStdoutMode/setStderrMode/setStdinMode discard that stream" },
    @{ Module = "threading"; Name = "Thread";                Target = "Thread.Thread";             Status = "partial";     Reason = "start() runs a non-capturing task on its own OS thread in an isolated VM (the Task model); a capturing closure runs synchronously on the calling thread because its shared cells are not Send-safe" },
    @{ Module = "threading"; Name = "Thread.name";           Target = "Thread.getName";           Status = "implemented"; Reason = "get/set through the native thread registry; a name set before start is applied when the thread is registered" },
    @{ Module = "threading"; Name = "Thread.daemon";         Target = "Thread.isDaemon";          Status = "implemented"; Reason = "registry flag decides normal-shutdown behavior: the exit hook joins non-daemon threads and detaches daemons, so a daemon never blocks process exit, and setDaemon raises RuntimeError once the thread has started; threads started from inside an isolated task VM are not tracked by the main VM's exit hook" },
    @{ Module = "threading"; Name = "Thread.is_alive";       Target = "Thread.isAlive";           Status = "implemented"; Reason = "registry-backed: true from start until the task finishes, false once joined or detached" },
    @{ Module = "threading"; Name = "Thread.ident";          Target = "Thread.getIdent";          Status = "implemented"; Reason = "OS thread identity from the registry (0 until the worker has started)" },
    @{ Module = "threading"; Name = "current_thread";        Target = "Thread.currentThread";      Status = "partial";     Reason = "returns a CurrentThread record with the same registry handle, ident, name and daemon as the started Thread (equals/equalsThread compare exactly those fields), but not the Thread instance itself: the instance lives in the caller's VM and cannot cross into the isolated VM where current_thread() runs" },
    @{ Module = "threading"; Name = "get_ident";             Target = "Thread.currentId";          Status = "implemented"; Reason = "same operation" },
    @{ Module = "threading"; Name = "Lock";                  Target = "Mutex.Mutex";               Status = "implemented"; Reason = "mutual-exclusion lock" },
    @{ Module = "threading"; Name = "Event";                 Target = "Event.Event";               Status = "implemented"; Reason = "same type" },
    @{ Module = "threading"; Name = "Event.wait";            Target = "Event.wait";                Status = "implemented"; Reason = "same operation" },
    @{ Module = "threading"; Name = "Event.set";             Target = "Event.set";                 Status = "implemented"; Reason = "same operation" },
    @{ Module = "threading"; Name = "local";                 Target = "ThreadLocal.ThreadLocal";   Status = "implemented"; Reason = "thread-local storage" },
    @{ Module = "threading"; Name = "active_count";          Target = "Thread.activeCount";         Status = "implemented"; Reason = "main thread plus live started threads; the .tr counter mirrors the native thread registry" },
    @{ Module = "asyncio"; Name = "run";                     Target = "Asyncio.run";               Status = "implemented"; Reason = "same operation" },
    @{ Module = "asyncio"; Name = "sleep";                   Target = "Asyncio.sleep";             Status = "implemented"; Reason = "same operation" },
    @{ Module = "asyncio"; Name = "gather";                  Target = "Asyncio.gather";            Status = "implemented"; Reason = "same operation" },
    @{ Module = "asyncio"; Name = "wait";                    Target = "Asyncio.wait";              Status = "implemented"; Reason = "same operation" },
    @{ Module = "asyncio"; Name = "wait_for";                Target = "Asyncio.waitFor";           Status = "implemented"; Reason = "same operation" },
    @{ Module = "asyncio"; Name = "create_task";             Target = "Asyncio.createTask";        Status = "implemented"; Reason = "same operation" },
    @{ Module = "asyncio"; Name = "Queue";                   Target = "Asyncio.Queue";             Status = "implemented"; Reason = "same type" },
    @{ Module = "asyncio"; Name = "Lock";                    Target = "Asyncio.Lock";              Status = "implemented"; Reason = "same type" },
    @{ Module = "asyncio"; Name = "Semaphore";               Target = "Asyncio.Semaphore";         Status = "implemented"; Reason = "same type" },
    @{ Module = "asyncio"; Name = "open_connection";         Target = "Asyncio.openTcpConnection"; Status = "implemented"; Reason = "TCP-only counterpart" },
    @{ Module = "asyncio"; Name = "start_server";            Target = "Asyncio.startTcpServer";    Status = "implemented"; Reason = "TCP-only counterpart" },
    @{ Module = "asyncio"; Name = "get_event_loop";          Target = "Asyncio.getEventLoop";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "asyncio"; Name = "new_event_loop";          Target = "Asyncio.newEventLoop";      Status = "implemented"; Reason = "same operation" },
    @{ Module = "asyncio"; Name = "shield";                  Target = "Asyncio.shield";           Status = "implemented"; Reason = "returns a wrapper task: cancelling the wrapper does not cancel the inner task, which runs to completion when the wrapper is stepped" },
    @{ Module = "asyncio"; Name = "to_thread";               Target = "Asyncio.toThread";         Status = "partial";     Reason = "runs the closure on an isolated OS thread via Task_spawn and copies a capturing closure's upvalues when they are Send-safe (captured mutations stay inside the task); the returned Future joins the task on first get(), which blocks the cooperative loop because it has no suspension point, and a non-Send-safe capture set runs synchronously on the loop thread" }
)

$cpythonModuleOrder = [System.Collections.Generic.List[string]]::new()
$cpythonModuleStats = @{}
$cpythonStatusCounts = [ordered]@{ implemented = 0; partial = 0; missing = 0 }
$cpythonResolved = [System.Collections.Generic.List[object]]::new()

foreach ($entry in $cpythonEntries) {
    $status = $entry.Status
    $file = ""
    $reason = $entry.Reason
    $pinned = ""
    if ($entry.ContainsKey("File") -and $entry.File) {
        $declName = $entry.Target.Substring($entry.Target.LastIndexOf('.') + 1)
        $pathKey = "$($entry.File).$declName"
        if ($pathDeclarations.ContainsKey($pathKey)) {
            $pinned = $pathDeclarations[$pathKey]
        }
    }
    if (-not [string]::IsNullOrEmpty($pinned)) {
        $file = $pinned
    } elseif ([string]::IsNullOrEmpty($entry.Target)) {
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

