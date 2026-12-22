<#
.SYNOPSIS
    Generate docs/reference/go-coverage.json: a curated Go standard library
    reference-vs-lib/tt report.

.DESCRIPTION
    GENERATED REPORT - never hand-edit docs/reference/go-coverage.json.

    Scans lib/tt/**/*.tr for public declarations (functions, classes,
    interfaces, enums, and public consts), then resolves every entry of the
    curated Go standard library reference table below against that index. A
    target is written as "<file-stem>.<declaration>" so same-named declarations
    in different files stay distinct.

    Statuses: implemented, partial, missing. "implemented" and "partial" are
    asserted only for entries that were actually compared; a target that no
    longer resolves is downgraded to "missing" instead of being claimed.
    This is a source-presence report with per-entry semantic notes, not proof
    of behavioral parity or tests.

    Only APIs that were actually compared are listed. To compare another API,
    add it to the table and rerun.

.EXAMPLE
    pwsh scripts/gen-go-coverage.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$sourceRoot = Join-Path $workspaceRoot "lib/tt"
$outputPath = Join-Path $workspaceRoot "docs/reference/go-coverage.json"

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
# Curated Go standard library reference table
# ---------------------------------------------------------------------------
# category, reference, target ("<file-stem>.<declaration>" or ""), status, reason.
# An empty target is always reported as missing, with `reason` explaining why.
$goEntries = [System.Collections.Generic.List[object]]::new()
function E([string]$category, [string]$reference, [string]$target, [string]$status, [string]$reason) {
    $script:goEntries.Add([ordered]@{
        category = $category; reference = $reference; target = $target; status = $status; reason = $reason
    })
}

# --- net/http --------------------------------------------------------------
E "net/http" "net/http.Get" "HttpClient.get" "implemented" "GET request"
E "net/http" "net/http.Post" "HttpClient.post" "implemented" "POST request"
E "net/http" "net/http.Put" "HttpClient.put" "implemented" "PUT request"
E "net/http" "net/http.Delete" "HttpClient.delete" "implemented" "DELETE request"
E "net/http" "net/http.Head" "HttpClient.head" "implemented" "HEAD request"
E "net/http" "net/http.NewRequest" "HttpRequest.HttpRequest" "implemented" "request value"
E "net/http" "net/http.Request" "HttpRequest.HttpRequest" "implemented" "request value"
E "net/http" "net/http.Response" "HttpResponse.HttpResponse" "implemented" "response value"
E "net/http" "net/http.Header" "HttpHeaders.HttpHeaders" "implemented" "header map"
E "net/http" "net/http.StatusText" "HttpStatus.reason" "implemented" "status reason phrase"
E "net/http" "net/http.Client" "HttpClient.HttpClient" "implemented" "HTTP client"
E "net/http" "net/http.Server" "TcpServer.TcpServer" "partial" "TCP server; no handler multiplexer"
E "net/http" "net/http.HandlerFunc" "UrlRouter.UrlRouter" "partial" "routing exists; no http.Handler adapter"
E "net/http" "net/http.Cookie" "HttpUtil.CookieJar" "partial" "cookie jar; no Cookie value type"
E "net/http" "net/http.ListenAndServe" "TcpServer.TcpServer" "partial" "serve loop lives on the TCP server"
E "net/http" "net/url.Parse" "Url.parse" "implemented" "parses a URL"
E "net/http" "net/url.URL" "Url.Url" "implemented" "URL value"
E "net/http" "net/url.QueryEscape" "Url.encodeComponent" "implemented" "percent-encoding"
E "net/http" "net/url.QueryUnescape" "Url.decodeComponent" "implemented" "percent-decoding"
E "net/http" "net/url.Values" "Url.parseQuery" "implemented" "query-string map"

# --- crypto/tls ------------------------------------------------------------
E "crypto/tls" "crypto/tls.Config" "SslExt.TlsConfig" "implemented" "TLS configuration"
E "crypto/tls" "crypto/tls.Dial" "Ssl.connect" "implemented" "opens a TLS connection"
E "crypto/tls" "crypto/tls.Conn" "Ssl.SslConnection" "implemented" "TLS connection handle"
E "crypto/tls" "crypto/tls.Listen" "" "missing" "TLS wrapping of a listener is not exposed"
E "crypto/tls" "crypto/x509.Certificate" "" "missing" "no X.509 certificate parse type; the context verifies peers"

# --- encoding/* ------------------------------------------------------------
E "encoding" "encoding/json.Marshal" "Json.dumps" "implemented" "value to JSON text"
E "encoding" "encoding/json.Unmarshal" "Json.loadsNative" "implemented" "JSON text to value"
E "encoding" "encoding/base64.StdEncoding" "Base64.encode" "implemented" "standard base64"
E "encoding" "encoding/hex.Encode" "Hex.encode" "implemented" "hex encoding"
E "encoding" "encoding/csv.Reader" "CsvReader.CsvReader" "implemented" "CSV reader"
E "encoding" "encoding/csv.Writer" "CsvWriter.CsvWriter" "implemented" "CSV writer"
E "encoding" "encoding/xml.Unmarshal" "Xml.parse" "implemented" "XML text to document"
E "encoding" "encoding/binary.BigEndian" "ByteOrder.encodeBigEndian" "partial" "explicit encode/decode helpers, no ByteOrder interface"
E "encoding" "encoding/gob" "" "missing" "no Go binary serialization format"

# --- compress --------------------------------------------------------------
E "compress" "compress/gzip" "Gzip.compress" "implemented" "gzip compression"
E "compress" "compress/zlib" "Zlib.compress" "implemented" "zlib compression"
E "compress" "compress/flate" "Zlib.compress" "partial" "zlib wraps deflate; no raw deflate stream"
E "compress" "compress/bzip2" "" "missing" "no bzip2 codec"
E "compress" "compress/lzw" "" "missing" "no LZW codec"
E "compress" "archive/tar" "Tar.TarReader" "implemented" "tar archive reader"
E "compress" "archive/zip" "ZipFile.ZipFile" "implemented" "zip archive"

# --- sync ------------------------------------------------------------------
E "sync" "sync.Mutex" "Mutex.Mutex" "implemented" "mutual exclusion"
E "sync" "sync.RWMutex" "SharedMutex.SharedMutex" "implemented" "reader/writer lock"
E "sync" "sync.WaitGroup" "CountDownLatch.CountDownLatch" "partial" "count-down latch; no add() after the wait begins"
E "sync" "sync.Once" "OnceFlag.OnceFlag" "implemented" "one-time init"
E "sync" "sync.Pool" "ObjectPool.ObjectPool" "implemented" "reusable object pool"
E "sync" "sync.Map" "ConcurrentHashMap.ConcurrentHashMap" "implemented" "concurrent map"
E "sync" "sync.Cond" "ConditionVariable.ConditionVariable" "implemented" "condition variable"
E "sync" "sync/atomic.Int32" "Atomic.AtomicInt" "implemented" "atomic 32-bit integer"
E "sync" "sync/atomic.Int64" "Atomic.AtomicLong" "implemented" "atomic 64-bit integer"

# --- context ---------------------------------------------------------------
E "context" "context.Context" "" "missing" "no cancellation-tree context type"
E "context" "context.WithCancel" "" "missing" "no cancellation-tree context type"
E "context" "context.WithTimeout" "" "missing" "no cancellation-tree context type"
E "context" "context.WithValue" "" "missing" "no cancellation-tree context type"
E "context" "context.Background" "" "missing" "no cancellation-tree context type"

# --- log/slog --------------------------------------------------------------
E "log/slog" "log.Logger" "Logger.Logger" "implemented" "levelled logger"
E "log/slog" "log/slog.Logger" "StructuredLogger.StructuredLogger" "implemented" "structured logger"
E "log/slog" "log/slog.Info" "StructuredLogger.info" "implemented" "info-level record"
E "log/slog" "log/slog.JSONHandler" "StructuredLogger.toJsonLine" "partial" "JSON line rendering; no pluggable handler"

# --- text/template ---------------------------------------------------------
E "text/template" "text/template.Template" "Template.substitute" "partial" "simple substitution, not Go template actions"
E "text/template" "text/template.FuncMap" "" "missing" "no template function map"
E "text/template" "html/template" "" "missing" "no template engine; HtmlEscape covers escaping only"

# --- testing ---------------------------------------------------------------
E "testing" "testing.T" "Assay.TestCase" "implemented" "test case with assertions"
E "testing" "testing.Main" "TestRunner.runAll" "implemented" "runs registered suites"
E "testing" "testing.B" "" "missing" "no benchmark harness"
E "testing" "testing/quick" "" "missing" "no property-based testing"

# --- os --------------------------------------------------------------------
E "os" "os.Open" "File.open" "implemented" "opens a file"
E "os" "os.ReadFile" "File.readBytes" "implemented" "reads whole file"
E "os" "os.WriteFile" "File.write" "implemented" "writes a file"
E "os" "os.Getenv" "Os.getEnv" "implemented" "reads an environment variable"
E "os" "os.Setenv" "Os.setEnv" "implemented" "sets an environment variable"
E "os" "os.Exit" "StdLib.exit" "implemented" "exits the process"
E "os" "os.Stat" "Os.stat" "implemented" "file metadata"
E "os" "os.Mkdir" "Os.mkdir" "implemented" "creates a directory"
E "os" "os.Remove" "Os.remove" "implemented" "removes a path"
E "os" "os.Args" "ArgsExt.parse" "partial" "argument parsing; no raw argv list"
E "os" "os.File" "File.File" "implemented" "file handle"

# --- time ------------------------------------------------------------------
E "time" "time.Now" "DateTime.now" "implemented" "current date-time"
E "time" "time.Sleep" "Time.sleepSeconds" "implemented" "sleeps for a duration"
E "time" "time.Duration" "Duration.Duration" "implemented" "duration value"
E "time" "time.Since" "Duration.between" "implemented" "elapsed duration"
E "time" "time.Format" "DateTime.strftime" "implemented" "pattern formatting"
E "time" "time.Parse" "IsoDate.parseIsoDate" "partial" "ISO date parsing only"

# --- math/rand -------------------------------------------------------------
E "math/rand" "math/rand.Int" "Random.nextInt" "implemented" "random integer"
E "math/rand" "math/rand.Float64" "Random.nextDouble" "implemented" "random double"
E "math/rand" "math/rand.Shuffle" "Sampling.shuffle" "implemented" "in-place shuffle"
E "math/rand" "math/rand.New" "Prng.PCG32" "implemented" "seeded generator"

# --- math/bits -------------------------------------------------------------
E "math/bits" "math/bits.OnesCount" "Bit.popcount" "implemented" "number of set bits"
E "math/bits" "math/bits.LeadingZeros" "Bit.countlZero" "implemented" "leading zero count"
E "math/bits" "math/bits.TrailingZeros" "Bit.countrZero" "implemented" "trailing zero count"
E "math/bits" "math/bits.RotateLeft" "Bit.rotl" "implemented" "rotate left"
E "math/bits" "math/bits.Len" "Bit.bitWidth" "implemented" "bit length"

# --- strings / unicode -----------------------------------------------------
E "strings" "strings.Split" "String.split" "implemented" "splits on a delimiter"
E "strings" "strings.Join" "String.join" "implemented" "joins with a separator"
E "strings" "strings.TrimSpace" "String.strip" "implemented" "trims whitespace"
E "strings" "strings.ToUpper" "String.toUpperCase" "implemented" "upper-cases"
E "strings" "strings.HasPrefix" "String.startsWith" "implemented" "prefix test"
E "strings" "strings.HasSuffix" "String.endsWith" "implemented" "suffix test"
E "strings" "strings.Contains" "String.contains" "implemented" "substring test"
E "strings" "strings.ReplaceAll" "String.replace" "implemented" "replaces every occurrence"
E "strings" "strings.Builder" "StringBuilder.StringBuilder" "implemented" "mutable string buffer"
E "strings" "unicode.IsLetter" "Unicodedata.isLetter" "implemented" "letter category"
E "strings" "unicode.IsDigit" "Unicodedata.isDigit" "implemented" "digit category"

# --- database/sql ----------------------------------------------------------
E "database/sql" "database/sql.Open" "Sqlite.SqliteConnection" "implemented" "SQLite connection"
E "database/sql" "database/sql.DB" "Sqlite.SqliteConnection" "partial" "concrete SQLite handle; no driver abstraction"
E "database/sql" "database/sql.Rows" "ResultSet.ResultSet" "implemented" "row cursor"
E "database/sql" "database/sql.Tx" "Sqlite.beginTransaction" "implemented" "transaction handle"
E "database/sql" "database/sql.Stmt" "SqlBuilder.SqlBuilder" "partial" "query building; no prepared-statement handle"
E "database/sql" "database/sql.NullString" "" "missing" "no nullable column wrapper"

# --- go tooling ------------------------------------------------------------
E "go tooling" "go/token.Token" "Tokenize.TokenInfo" "partial" "scanner token record; no standalone Token enum type"
E "go tooling" "go/scanner" "Tokenize.TokenScanner" "implemented" "source tokenizer"
E "go tooling" "go/ast" "Ast.AstExpr" "partial" "expression node hierarchy; not a full Go AST"
E "go tooling" "go/parser.ParseFile" "" "missing" "no Go source parser"

# ---------------------------------------------------------------------------
# Resolve entries
# ---------------------------------------------------------------------------

$categoryOrder = [System.Collections.Generic.List[string]]::new()
$categoryStats = @{}
$statusCounts = [ordered]@{ implemented = 0; partial = 0; missing = 0 }
$resolvedEntries = [System.Collections.Generic.List[object]]::new()

foreach ($entry in $goEntries) {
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
    generated     = "scripts/gen-go-coverage.ps1"
    source        = "Go standard library (net/http, crypto/tls, encoding/*, compress, sync, context, log/slog, text/template, testing, os, time, math/rand, strings/unicode, database/sql, go tooling)"
    scope         = "Curated subset: only APIs that were actually compared against lib/tt. Not a full Go standard library audit."
    disclaimer    = "Source-presence comparison with per-entry semantic notes. 'implemented' does not imply tests, backend parity, or byte-for-byte Go equivalence; 'partial' and 'missing' name the difference."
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
