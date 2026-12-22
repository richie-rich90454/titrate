<#
.SYNOPSIS
    Generate docs/reference/julia-coverage.json: a curated Julia Base/Stdlib
    reference-vs-lib/tt report.

.DESCRIPTION
    GENERATED REPORT - never hand-edit docs/reference/julia-coverage.json.

    Scans lib/tt/**/*.tr for public declarations (functions, classes,
    interfaces, enums, and public consts), then resolves every entry of the
    curated Julia reference table below against that index. A target is
    written as "<file-stem>.<declaration>" so same-named declarations in
    different files stay distinct.

    Statuses: implemented, partial, missing. "implemented" and "partial" are
    asserted only for entries that were actually compared; a target that no
    longer resolves is downgraded to "missing" instead of being claimed.
    This is a source-presence report with per-entry semantic notes, not proof
    of behavioral parity or tests.

    Only APIs that were actually compared are listed. To compare another API,
    add it to the table and rerun.

.EXAMPLE
    pwsh scripts/gen-julia-coverage.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$sourceRoot = Join-Path $workspaceRoot "lib/tt"
$outputPath = Join-Path $workspaceRoot "docs/reference/julia-coverage.json"

if (-not (Test-Path -LiteralPath $sourceRoot -PathType Container)) {
    throw "Standard library source root not found: $sourceRoot"
}

# ---------------------------------------------------------------------------
# Declaration index: "<file-stem>.<name>" -> "lib/tt/<relative path>"
# ---------------------------------------------------------------------------

$relativePaths = [System.Collections.Generic.List[string]]::new()
foreach ($file in Get-ChildItem -LiteralPath $sourceRoot -Filter "*.tr" -File -Recurse) {
    $relativePaths.Add($file.FullName.Substring($sourceRoot.Length + 1).Replace("\", "/"))
}
$relativePaths.Sort([System.StringComparer]::Ordinal)

$declarations = [System.Collections.Generic.Dictionary[string, string]]::new([System.StringComparer]::Ordinal)
$containerDeclaration = [regex]'^\s*(?:public\s+)?(?<kind>interface|class|enum)\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'
$fnDeclaration = [regex]'^\s*(?<access>public\s+|private\s+)?fn\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'
$constDeclaration = [regex]'^\s*public\s+const\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'

foreach ($relative in $relativePaths) {
    $stem = [System.IO.Path]::GetFileNameWithoutExtension($relative)
    $stack = [System.Collections.Generic.List[object]]::new()
    $depth = 0
    foreach ($rawLine in [System.IO.File]::ReadLines((Join-Path $sourceRoot $relative))) {
        $line = $rawLine -replace '//.*$', ''
        $line = $line -replace '"(?:\\.|[^"\\])*"', '""'
        $line = $line -replace "'(?:\\.|[^'\\])*'", "''"

        $container = $containerDeclaration.Match($line)
        if ($container.Success) {
            $stack.Add([ordered]@{ kind = $container.Groups["kind"].Value; depth = $depth })
            $key = "$stem.$($container.Groups["name"].Value)"
            if (-not $declarations.ContainsKey($key)) { $declarations[$key] = "lib/tt/$relative" }
        }

        $fn = $fnDeclaration.Match($line)
        if ($fn.Success) {
            $inInterface = $stack.Count -gt 0 -and $stack[$stack.Count - 1].kind -eq "interface"
            $isPublic = $fn.Groups["access"].Value.Trim() -eq "public"
            if ($isPublic -or $inInterface) {
                $key = "$stem.$($fn.Groups["name"].Value)"
                if (-not $declarations.ContainsKey($key)) { $declarations[$key] = "lib/tt/$relative" }
            }
        }

        $const = $constDeclaration.Match($line)
        if ($const.Success) {
            $key = "$stem.$($const.Groups["name"].Value)"
            if (-not $declarations.ContainsKey($key)) { $declarations[$key] = "lib/tt/$relative" }
        }

        $depth += ($line.ToCharArray() | Where-Object { $_ -eq '{' }).Count
        $depth -= ($line.ToCharArray() | Where-Object { $_ -eq '}' }).Count
        while ($stack.Count -gt 0 -and $depth -le $stack[$stack.Count - 1].depth) {
            $stack.RemoveAt($stack.Count - 1)
        }
    }
}

# ---------------------------------------------------------------------------
# Curated Julia Base/Stdlib reference table
# ---------------------------------------------------------------------------
# category, reference, target ("<file-stem>.<declaration>" or ""), status, reason.
# An empty target is always reported as missing, with `reason` explaining why.
$juliaEntries = [System.Collections.Generic.List[object]]::new()
function E([string]$category, [string]$reference, [string]$target, [string]$status, [string]$reason) {
    $script:juliaEntries.Add([ordered]@{
        category = $category; reference = $reference; target = $target; status = $status; reason = $reason
    })
}

# --- Arrays and broadcasting ----------------------------------------------
E "Arrays/broadcasting" "Vector{T}" "ArrayList.ArrayList" "implemented" "resizable vector"
E "Arrays/broadcasting" "Array{T,N}" "NDArray.NDArray" "implemented" "n-dimensional dense array"
E "Arrays/broadcasting" "Matrix{T}" "Matrix.Matrix" "implemented" "two-dimensional array"
E "Arrays/broadcasting" "zeros" "NDArray.zeros" "implemented" "zero-filled array"
E "Arrays/broadcasting" "ones" "NDArray.ones" "implemented" "one-filled array"
E "Arrays/broadcasting" "range / colon" "NDArrayGen.arange" "implemented" "evenly spaced values"
E "Arrays/broadcasting" "linspace" "NDArrayGen.linspace" "implemented" "linear spacing"
E "Arrays/broadcasting" "reshape" "NDArray.reshape" "implemented" "view with new shape"
E "Arrays/broadcasting" "broadcast" "Broadcast.broadcastTo" "implemented" "expands to a shape"
E "Arrays/broadcasting" "broadcasting arithmetic" "Broadcast.broadcastArrays" "partial" "shape helper only; elementwise kernels live on NDArrayMath"
E "Arrays/broadcasting" "push!" "ArrayList.add" "implemented" "appends an element"
E "Arrays/broadcasting" "map" "Algorithms.transform" "implemented" "applies a function"
E "Arrays/broadcasting" "filter" "CollectionOps.find" "partial" "find, not a predicate filter that returns a new array"
E "Arrays/broadcasting" "reduce" "Algorithms.accumulate" "implemented" "left fold"
E "Arrays/broadcasting" "sort" "Algorithms.sort" "implemented" "in-place sort"
E "Arrays/broadcasting" "reverse" "Algorithms.reverse" "implemented" "reverses in place"
E "Arrays/broadcasting" "unique" "Algorithms.unique" "implemented" "distinct values"
E "Arrays/broadcasting" "findall" "CollectionOps.find" "partial" "first match only, not all indices"
E "Arrays/broadcasting" "enumerate" "Iterator.enumerate" "implemented" "index plus element"
E "Arrays/broadcasting" "length" "CollectionOps.count" "implemented" "element count"
E "Arrays/broadcasting" "sum" "CollectionOps.sum" "implemented" "sums a collection"
E "Arrays/broadcasting" "maximum" "CollectionOps.max" "implemented" "largest element"
E "Arrays/broadcasting" "minimum" "CollectionOps.min" "implemented" "smallest element"
E "Arrays/broadcasting" "vcat" "MatrixOps.concatVertical" "implemented" "stacks rows"
E "Arrays/broadcasting" "hcat" "MatrixOps.concatHorizontal" "implemented" "stacks columns"
E "Arrays/broadcasting" "eachindex" "" "missing" "no index iterator over arbitrary axes"
E "Arrays/broadcasting" "Iterators.partition" "Chunked.chunked" "partial" "fixed-size chunking; no partitioned iterator"

# --- Linear algebra --------------------------------------------------------
E "Linear algebra" "lu" "LuDecomposition.luDecompose" "implemented" "LU factorization"
E "Linear algebra" "qr" "QrDecomposition.qrHouseholder" "implemented" "Householder QR"
E "Linear algebra" "svd" "Svd.svd" "implemented" "singular value decomposition"
E "Linear algebra" "eigen" "Eigen.eigenvalues" "implemented" "eigenvalues"
E "Linear algebra" "cholesky" "Cholesky.cholesky" "implemented" "Cholesky factorization"
E "Linear algebra" "\\ (solve)" "MatrixDecomp.solve" "implemented" "solves a linear system"
E "Linear algebra" "inv" "MatrixDecomp.inverse" "implemented" "matrix inverse"
E "Linear algebra" "det" "MatrixProps.determinant" "implemented" "determinant"
E "Linear algebra" "norm" "MatrixProps.norm" "implemented" "matrix norm"
E "Linear algebra" "dot" "NDArrayLinalg.dot" "implemented" "vector dot product"
E "Linear algebra" "cross" "MatrixOps.cross" "implemented" "3-vector cross product"
E "Linear algebra" "transpose" "Matrix.transpose" "implemented" "transpose"
E "Linear algebra" "tr" "Matrix.trace" "implemented" "trace"

# --- Statistics ------------------------------------------------------------
E "Statistics" "mean" "Statistics.mean" "implemented" "arithmetic mean"
E "Statistics" "median" "Statistics.median" "implemented" "median"
E "Statistics" "std" "Statistics.stdev" "implemented" "sample standard deviation"
E "Statistics" "var" "Statistics.variance" "implemented" "sample variance"
E "Statistics" "cor" "Statistics.correlation" "implemented" "correlation"
E "Statistics" "cov" "Statistics.covariance" "implemented" "covariance"
E "Statistics" "quantile" "QuantileExt.quantile" "implemented" "quantiles"
E "Statistics" "histogram" "Histogram.histogram" "implemented" "binned counts"
E "Statistics" "kde" "Kde.kdeGaussian" "implemented" "Gaussian kernel density"
E "Statistics" "mad" "Statistics.mad" "implemented" "median absolute deviation"
E "Statistics" "iqr" "Statistics.interquartileRange" "implemented" "interquartile range"
E "Statistics" "sem" "Statistics.standardError" "implemented" "standard error of the mean"

# --- Distributions and random ---------------------------------------------
E "Distributions" "Normal" "StatsDist.NormalDist" "implemented" "normal distribution"
E "Distributions" "Uniform" "StatsDist.UniformDist" "implemented" "uniform distribution"
E "Distributions" "Beta" "StatsDist.BetaDist" "implemented" "beta distribution"
E "Distributions" "Gamma" "StatsDist.GammaDist" "implemented" "gamma distribution"
E "Distributions" "Binomial" "StatsDist.BinomialDist" "implemented" "binomial distribution"
E "Distributions" "Poisson" "StatsDist.PoissonDist" "implemented" "Poisson distribution"
E "Distributions" "Exponential" "StatsDist.ExponentialDist" "implemented" "exponential distribution"
E "Distributions" "rand" "Random.random" "implemented" "uniform draw"
E "Distributions" "randn" "Random.nextGaussian" "implemented" "standard normal draw"
E "Distributions" "sample" "Sampling.sample" "implemented" "sample without replacement"
E "Distributions" "shuffle" "Sampling.shuffle" "implemented" "in-place shuffle"

# --- Dates -----------------------------------------------------------------
E "Dates" "Date" "IsoDate.IsoDate" "partial" "ISO date value; no calendar arithmetic type"
E "Dates" "DateTime" "DateTime.DateTime" "implemented" "date-time value"
E "Dates" "Day / Hour" "Duration.Duration" "implemented" "duration value"
E "Dates" "today" "DateTime.now" "partial" "current instant, not a date-only value"
E "Dates" "Dates.format" "DateTime.strftime" "implemented" "pattern formatting"

# --- Strings and parsing ---------------------------------------------------
E "Strings/parsing" "split" "String.split" "implemented" "splits on a delimiter"
E "Strings/parsing" "join" "String.join" "implemented" "joins with a separator"
E "Strings/parsing" "strip" "String.strip" "implemented" "trims whitespace"
E "Strings/parsing" "replace" "String.replace" "implemented" "replaces occurrences"
E "Strings/parsing" "startswith" "String.startsWith" "implemented" "prefix test"
E "Strings/parsing" "parse(Int, s)" "Integer.parseInt" "implemented" "string to int"
E "Strings/parsing" "parse(Float64, s)" "Double.parse" "implemented" "string to double"
E "Strings/parsing" "JSON.parse" "Json.parse" "implemented" "JSON text to value"
E "Strings/parsing" "open" "File.open" "implemented" "opens a file"
E "Strings/parsing" "readlines" "File.readLine" "partial" "one line at a time, not the whole file"

# --- ODE / solvers ---------------------------------------------------------
E "ODE/solvers" "solve (ODE)" "CalculusODE.solveODERK45" "implemented" "Runge-Kutta 4/5 integrator"
E "ODE/solvers" "optimize" "Optimization.gradientDescent" "implemented" "gradient descent"
E "ODE/solvers" "ODEProblem" "" "missing" "no problem/state protocol; solvers take callbacks"
E "ODE/solvers" "find_zero" "" "missing" "no root-finding entry point"

# ---------------------------------------------------------------------------
# Resolve entries
# ---------------------------------------------------------------------------

$categoryOrder = [System.Collections.Generic.List[string]]::new()
$categoryStats = @{}
$statusCounts = [ordered]@{ implemented = 0; partial = 0; missing = 0 }
$resolvedEntries = [System.Collections.Generic.List[object]]::new()

foreach ($entry in $juliaEntries) {
    $status = $entry.status
    $file = ""
    $reason = $entry.reason
    if ([string]::IsNullOrEmpty($entry.target)) {
        $status = "missing"
    } elseif ($declarations.ContainsKey($entry.target)) {
        $file = $declarations[$entry.target]
    } else {
        $status = "missing"
        $reason = "target '$($entry.target)' has no public declaration under lib/tt"
    }

    $titrate = ""
    if (-not [string]::IsNullOrEmpty($file)) {
        $relative = $file.Substring("lib/tt/".Length)
        $module = "tt::" + $relative.Substring(0, $relative.Length - 3).Replace("/", "::")
        $declName = $entry.target.Substring($entry.target.LastIndexOf('.') + 1)
        $titrate = "$module.$declName"
    }

    if (-not $categoryStats.ContainsKey($entry.category)) {
        $categoryOrder.Add($entry.category)
        $categoryStats[$entry.category] = [ordered]@{
            id = $entry.category; compared = 0; implemented = 0; partial = 0; missing = 0
        }
    }
    $stat = $categoryStats[$entry.category]
    $stat.compared++
    $stat[$status]++
    $statusCounts[$status]++

    $resolvedEntries.Add([ordered]@{
        category  = $entry.category
        reference = $entry.reference
        titrate   = $titrate
        status    = $status
        file      = $file
        reason    = $reason
    })
}

$categories = [System.Collections.Generic.List[object]]::new()
foreach ($id in $categoryOrder) {
    $categories.Add($categoryStats[$id])
}

$report = [ordered]@{
    schemaVersion = 1
    generated     = "scripts/gen-julia-coverage.ps1"
    source        = "Julia Base and standard libraries (arrays, linear algebra, statistics, distributions, random, dates, strings, parsing, ODE/solvers)"
    scope         = "Curated subset: only APIs that were actually compared against lib/tt. Not a full Julia Base audit."
    disclaimer    = "Source-presence comparison with per-entry semantic notes. 'implemented' does not imply tests, backend parity, or byte-for-byte Julia equivalence; 'partial' and 'missing' name the difference."
    summary       = [ordered]@{
        categories  = $categories.Count
        compared    = $resolvedEntries.Count
        implemented = $statusCounts["implemented"]
        partial     = $statusCounts["partial"]
        missing     = $statusCounts["missing"]
    }
    categories    = $categories
    entries       = $resolvedEntries
}

$json = $report | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($outputPath, $json + "`n", [System.Text.UTF8Encoding]::new($false))

Write-Host "Wrote $outputPath"
Write-Host "  categories:        $($categories.Count)"
Write-Host "  compared entries:  $($resolvedEntries.Count)"
Write-Host "  implemented:       $($statusCounts["implemented"])"
Write-Host "  partial:           $($statusCounts["partial"])"
Write-Host "  missing:           $($statusCounts["missing"])"
foreach ($id in $categoryOrder) {
    $stat = $categoryStats[$id]
    Write-Host ("  {0,-22} compared={1,-4} implemented={2,-4} partial={3,-3} missing={4}" -f $id, $stat.compared, $stat.implemented, $stat.partial, $stat.missing)
}
