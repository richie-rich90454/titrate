<#
.SYNOPSIS
    Generate docs/reference/r-coverage.json: a curated R base/stats
    reference-vs-lib/tt report.

.DESCRIPTION
    GENERATED REPORT - never hand-edit docs/reference/r-coverage.json.

    Scans lib/tt/**/*.tr for public declarations (functions, classes,
    interfaces, enums, and public consts), then resolves every entry of the
    curated R reference table below against that index. A target is written as
    "<file-stem>.<declaration>" so same-named declarations in different files
    stay distinct.

    Statuses: implemented, partial, missing. "implemented" and "partial" are
    asserted only for entries that were actually compared; a target that no
    longer resolves is downgraded to "missing" instead of being claimed.
    This is a source-presence report with per-entry semantic notes, not proof
    of behavioral parity or tests.

    Only APIs that were actually compared are listed. To compare another API,
    add it to the table and rerun.

.EXAMPLE
    pwsh scripts/gen-r-coverage.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$sourceRoot = Join-Path $workspaceRoot "lib/tt"
$outputPath = Join-Path $workspaceRoot "docs/reference/r-coverage.json"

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
# Curated R base/stats reference table
# ---------------------------------------------------------------------------
# category, reference, target ("<file-stem>.<declaration>" or ""), status, reason.
# An empty target is always reported as missing, with `reason` explaining why.
$rEntries = [System.Collections.Generic.List[object]]::new()
function E([string]$category, [string]$reference, [string]$target, [string]$status, [string]$reason) {
    $script:rEntries.Add([ordered]@{
        category = $category; reference = $reference; target = $target; status = $status; reason = $reason
    })
}

# --- Vectors ---------------------------------------------------------------
E "Vectors" "c()" "Array.Array" "implemented" "ordered collection"
E "Vectors" "vector()" "ArrayList.ArrayList" "implemented" "resizable vector"
E "Vectors" "numeric()" "ArrayList.ArrayList" "partial" "untyped dynamic array; no typed numeric vector"
E "Vectors" "seq()" "Range.Range" "implemented" "integer range"
E "Vectors" "rep()" "Ranges.repeat" "implemented" "repeats a value"
E "Vectors" "length()" "CollectionOps.count" "implemented" "element count"
E "Vectors" "sort()" "Algorithms.sort" "implemented" "sorts in place"
E "Vectors" "rev()" "Algorithms.reverse" "implemented" "reverses in place"
E "Vectors" "unique()" "Algorithms.unique" "implemented" "distinct values"
E "Vectors" "which()" "CollectionOps.find" "partial" "first match only, not all indices"
E "Vectors" "sum()" "CollectionOps.sum" "implemented" "sums a collection"
E "Vectors" "max()" "CollectionOps.max" "implemented" "largest element"
E "Vectors" "min()" "CollectionOps.min" "implemented" "smallest element"
E "Vectors" "mean()" "Statistics.mean" "implemented" "arithmetic mean"
E "Vectors" "median()" "Statistics.median" "implemented" "median"
E "Vectors" "sd()" "Statistics.stdev" "implemented" "sample standard deviation"
E "Vectors" "var()" "Statistics.variance" "implemented" "sample variance"
E "Vectors" "cor()" "Statistics.correlation" "implemented" "correlation"
E "Vectors" "cov()" "Statistics.covariance" "implemented" "covariance"
E "Vectors" "quantile()" "QuantileExt.quantile" "implemented" "quantiles"
E "Vectors" "mad()" "Statistics.mad" "implemented" "median absolute deviation"
E "Vectors" "IQR()" "Statistics.interquartileRange" "implemented" "interquartile range"

# --- Data frames -----------------------------------------------------------
E "Data frames" "data.frame()" "DataFrame.DataFrame" "implemented" "column-oriented table"
E "Data frames" "read.csv()" "CsvReader.CsvReader" "implemented" "CSV reader"
E "Data frames" "write.csv()" "CsvWriter.CsvWriter" "implemented" "CSV writer"
E "Data frames" "head()" "DataFrame.head" "implemented" "first rows"
E "Data frames" "tail()" "DataFrame.tail" "implemented" "last rows"
E "Data frames" "subset()" "DataFrame.filter" "implemented" "row filter"
E "Data frames" "merge()" "DataFrame.join" "implemented" "joins two frames"
E "Data frames" "aggregate()" "DataFrame.aggregate" "implemented" "grouped aggregation"
E "Data frames" "tapply()" "DataFrame.groupBy" "implemented" "groups rows by key"
E "Data frames" "nrow()" "DataFrame.rowCount" "implemented" "row count"
E "Data frames" "ncol()" "DataFrame.columnCount" "implemented" "column count"
E "Data frames" "summary()" "DataFrame.describe" "implemented" "column summaries"
E "Data frames" "order()" "Algorithms.sort" "partial" "sorts a list, not rows by column"
E "Data frames" "with() / within()" "" "missing" "no evaluation environment over frame columns"

# --- Apply family ----------------------------------------------------------
E "Apply family" "lapply()" "ArrayList.map" "implemented" "maps a function over a list"
E "Apply family" "sapply()" "ArrayList.map" "partial" "always returns a list; no simplification to a vector"
E "Apply family" "Map()" "ArrayList.map" "implemented" "maps a function"
E "Apply family" "Filter()" "ArrayList.filter" "implemented" "keeps matching elements"
E "Apply family" "Reduce()" "Functools.reduce" "implemented" "left fold"
E "Apply family" "apply()" "DataFrame.aggregate" "partial" "column aggregation; no MARGIN selector"
E "Apply family" "mapply()" "" "missing" "no elementwise multi-argument map"
E "Apply family" "vapply()" "" "missing" "no typed result template"

# --- Distributions ---------------------------------------------------------
E "Distributions" "dnorm / pnorm" "StatsDist.NormalDist" "partial" "density and CDF live on the distribution object"
E "Distributions" "dbinom" "StatsDist.BinomialDist" "partial" "distribution object instead of d/p/q/r functions"
E "Distributions" "dunif" "StatsDist.UniformDist" "partial" "distribution object instead of d/p/q/r functions"
E "Distributions" "dgamma" "StatsDist.GammaDist" "partial" "distribution object instead of d/p/q/r functions"
E "Distributions" "dbeta" "StatsDist.BetaDist" "partial" "distribution object instead of d/p/q/r functions"
E "Distributions" "dpois" "StatsDist.PoissonDist" "partial" "distribution object instead of d/p/q/r functions"
E "Distributions" "dexp" "StatsDist.ExponentialDist" "partial" "distribution object instead of d/p/q/r functions"
E "Distributions" "runif()" "Random.uniform" "implemented" "uniform draw"
E "Distributions" "rnorm()" "Random.nextGaussian" "implemented" "standard normal draw"

# --- Statistical tests -----------------------------------------------------
E "Statistical tests" "t.test()" "StatisticalTests.twoSampleT" "implemented" "two-sample t statistic"
E "Statistical tests" "chisq.test()" "Statistics.chiSquaredTest" "implemented" "chi-squared test"
E "Statistical tests" "cor.test()" "Correlation.pearson" "partial" "correlation only; no p-value wrapper"
E "Statistical tests" "wilcox.test()" "" "missing" "no rank-based nonparametric test"
E "Statistical tests" "aov() / anova()" "" "missing" "no analysis-of-variance entry point"
E "Statistical tests" "prop.test()" "" "missing" "no proportion test"

# --- Linear models ---------------------------------------------------------
E "Linear models" "lm()" "LinearRegression.fit" "implemented" "ordinary least squares"
E "Linear models" "glm()" "LogisticRegression.fit" "partial" "logistic family only"
E "Linear models" "predict()" "LinearRegression.predict" "implemented" "fitted values"
E "Linear models" "summary(lm)" "Regression.rSquared" "partial" "fit metrics only; no coefficient table"
E "Linear models" "coefficients()" "" "missing" "no coefficient accessor"
E "Linear models" "residuals()" "" "missing" "no residual accessor"

# --- Time series -----------------------------------------------------------
E "Time series" "ts()" "TimeSeries.TimeSeries" "implemented" "indexed series"
E "Time series" "arima()" "TimeSeries.arimaFit" "implemented" "ARIMA fit"
E "Time series" "forecast()" "TimeSeries.arimaForecast" "implemented" "ARIMA forecast"
E "Time series" "acf()" "TimeSeries.acf" "implemented" "autocorrelation"
E "Time series" "pacf()" "TimeSeries.partialAutocorrelation" "implemented" "partial autocorrelation"
E "Time series" "decompose()" "" "missing" "no seasonal decomposition"

# --- Graphics --------------------------------------------------------------
E "Graphics" "plot()" "Draw.drawLine" "partial" "raster drawing primitive; no high-level plot"
E "Graphics" "lines()" "Draw.drawLine" "implemented" "draws a line segment"
E "Graphics" "points()" "Draw.drawCircle" "partial" "circle primitive; no scatter layer"
E "Graphics" "hist()" "Histogram.histogram" "implemented" "binned counts"
E "Graphics" "barplot()" "" "missing" "no bar-chart renderer"
E "Graphics" "boxplot()" "" "missing" "no box-plot renderer"
E "Graphics" "legend()" "" "missing" "no plot legend"
E "Graphics" "par()" "" "missing" "no graphics parameter state"

# ---------------------------------------------------------------------------
# Resolve entries
# ---------------------------------------------------------------------------

$categoryOrder = [System.Collections.Generic.List[string]]::new()
$categoryStats = @{}
$statusCounts = [ordered]@{ implemented = 0; partial = 0; missing = 0 }
$resolvedEntries = [System.Collections.Generic.List[object]]::new()

foreach ($entry in $rEntries) {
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
    generated     = "scripts/gen-r-coverage.ps1"
    source        = "R base and stats packages (vectors, data frames, apply family, distributions, statistical tests, linear models, time series, graphics)"
    scope         = "Curated subset: only APIs that were actually compared against lib/tt. Not a full R base audit."
    disclaimer    = "Source-presence comparison with per-entry semantic notes. 'implemented' does not imply tests, backend parity, or byte-for-byte R equivalence; 'partial' and 'missing' name the difference."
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
