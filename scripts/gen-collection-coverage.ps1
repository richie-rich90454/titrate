<#
.SYNOPSIS
    Generate the Phase 15 per-entry collection coverage inventory.

.DESCRIPTION
    GENERATED REPORT - never hand-edit docs/collection-coverage.json.

    Reads the three reference-list JSON files under docs/, scans lib/tt/**/*.tr
    for public class and public fn declarations, and resolves every reference
    entry to a concrete Titrate class through the deterministic alias table
    below. Statuses: implemented, partial, missing, explicitly-excluded. Only
    source presence is checked; this is not evidence of tests or backend parity.

.EXAMPLE
    pwsh scripts/gen-collection-coverage.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$sourceRoot = Join-Path $workspaceRoot "lib/tt"
$outputPath = Join-Path $workspaceRoot "docs/collection-coverage.json"

# Family, source label, and reference-list file. Order is part of the output.
$lists = @(
    [ordered]@{ family = "java";   source = "Java Collections Framework (ROADMAP.md §21)";       file = "docs/collections-java.json" },
    [ordered]@{ family = "cpp";    source = "C++ STL containers (ROADMAP.md §21)";                file = "docs/collections-cpp.json" },
    [ordered]@{ family = "python"; source = "Python collections/itertools/functools (ROADMAP.md §21)"; file = "docs/collections-python.json" }
)

# Deterministic alias table: "family/reference-name" = Titrate class name.
# Duplicated in trc/tests/collection_coverage.rs; keep both in sync.
$alias = @{
    "java/List"                   = "List"
    "java/ArrayList"              = "ArrayList"
    "java/LinkedList"             = "LinkedList"
    "java/Deque"                  = "Deque"
    "java/ArrayDeque"             = "ArrayDeque"
    "java/Queue"                  = "Queue"
    "java/PriorityQueue"          = "PriorityQueue"
    "java/Set"                    = "Set"
    "java/HashSet"                = "HashSet"
    "java/LinkedHashSet"          = "LinkedHashSet"
    "java/TreeSet"                = "TreeSet"
    "java/Map"                    = "Map"
    "java/HashMap"                = "HashMap"
    "java/LinkedHashMap"          = "LinkedHashMap"
    "java/TreeMap"                = "TreeMap"
    "java/BitSet"                 = "BitSet"
    "java/EnumMap"                = "EnumMap"
    "java/EnumSet"                = "EnumSet"
    "java/WeakHashMap"            = "WeakHashMap"
    "java/IdentityHashMap"        = "IdentityHashMap"
    "java/LinkedBlockingQueue"    = "LinkedBlockingQueue"
    "java/ArrayBlockingQueue"     = "ArrayBlockingQueue"
    "java/PriorityBlockingQueue"  = "PriorityBlockingQueue"
    "java/DelayQueue"             = "DelayQueue"
    "java/LinkedTransferQueue"    = "LinkedTransferQueue"
    "java/SynchronousQueue"       = "SynchronousQueue"
    "java/Properties"             = "Properties"
    "java/Vector"                 = "Vector"
    "java/Stack"                  = "Stack"
    "java/Hashtable"              = "Hashtable"
    "java/Iterator"               = "ArrayListIterator"
    "java/Comparator"             = "CmpKey"

    "cpp/vector"                  = "Vector"
    "cpp/deque"                   = "Deque"
    "cpp/list"                    = "List"
    "cpp/forward_list"            = "ForwardList"
    "cpp/array"                   = "Array"
    "cpp/set"                     = "Set"
    "cpp/multiset"                = "MultiSet"
    "cpp/unordered_set"           = "HashSet"
    "cpp/unordered_multiset"      = "UnorderedMultiSet"
    "cpp/map"                     = "Map"
    "cpp/multimap"                = "MultiMap"
    "cpp/unordered_map"           = "HashMap"
    "cpp/unordered_multimap"      = "UnorderedMultiMap"
    "cpp/bitset"                  = "BitSet"
    "cpp/queue"                   = "Queue"
    "cpp/priority_queue"          = "PriorityQueue"
    "cpp/stack"                   = "Stack"
    "cpp/tuple"                   = "Tuple2"

    "python/list"                 = "List"
    "python/dict"                 = "Map"
    "python/set"                  = "Set"
    "python/frozenset"            = "FrozenSet"
    "python/tuple"                = "Tuple2"
    "python/deque"                = "Deque"
    "python/defaultdict"          = "defaultdict"
    "python/OrderedDict"          = "OrderedDict"
    "python/Counter"              = "Counter"
    "python/ChainMap"             = "ChainMap"
    "python/namedtuple"           = "namedTuple"
    "python/UserDict"             = "UserDict"
    "python/UserList"             = "UserList"
    "python/UserString"           = "UserString"
    "python/heapq"                = "PriorityQueue"
    "python/bisect"               = "SortedList"
    "python/array"                = "PythonArray"
    "python/weakref"              = "WeakRef"
    "python/itertools"            = "LazySeq"
    "python/functools"            = "Partial"
}

if (-not (Test-Path -LiteralPath $sourceRoot -PathType Container)) {
    throw "Standard library source root not found: $sourceRoot"
}

$classDeclaration = [regex]'^\s*public\s+class\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'
$fnDeclaration = [regex]'^\s*public\s+fn\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'

# Files are visited in ordinal order so the first declaration for a name is
# always the same file; no timestamps or unordered enumerations enter the JSON.
$relativePaths = [System.Collections.Generic.List[string]]::new()
foreach ($file in Get-ChildItem -LiteralPath $sourceRoot -Filter "*.tr" -File -Recurse) {
    $relativePaths.Add($file.FullName.Substring($sourceRoot.Length + 1).Replace("\", "/"))
}
$relativePaths.Sort([System.StringComparer]::Ordinal)

$classFile = @{}
$fnCount = 0
foreach ($relative in $relativePaths) {
    foreach ($line in [System.IO.File]::ReadLines((Join-Path $sourceRoot $relative))) {
        $classMatch = $classDeclaration.Match($line)
        if ($classMatch.Success -and -not $classFile.ContainsKey($classMatch.Groups["name"].Value)) {
            $classFile[$classMatch.Groups["name"].Value] = "lib/tt/$relative"
        }
        if ($fnDeclaration.IsMatch($line)) { $fnCount++ }
    }
}

$reportLists = [System.Collections.Generic.List[object]]::new()
$reportEntries = [System.Collections.Generic.List[object]]::new()

foreach ($list in $lists) {
    $listPath = Join-Path $workspaceRoot $list.file
    $data = Get-Content -LiteralPath $listPath -Raw | ConvertFrom-Json
    $reportLists.Add([ordered]@{
        family = $list.family
        source = $list.source
        file   = $list.file
        count  = @($data.entries).Count
    })

    foreach ($entry in $data.entries) {
        $key = "$($list.family)/$($entry.name)"
        if (-not $alias.ContainsKey($key)) {
            throw "No alias-table mapping for reference entry '$key'. Update this script and the Rust test together."
        }
        $target = $alias[$key]
        if ($classFile.ContainsKey($target)) {
            $status = "implemented"
            $file = $classFile[$target]
            if ($target.Equals($entry.name, [System.StringComparison]::OrdinalIgnoreCase)) {
                $reason = ""
            } else {
                $reason = "alias: $($entry.name) represented by Titrate class $target"
            }
        } else {
            $status = "missing"
            $file = ""
            $reason = "no public class '$target' declared under lib/tt"
        }
        $reportEntries.Add([ordered]@{
            name   = $entry.name
            family = $list.family
            status = $status
            file   = $file
            reason = $reason
        })
    }
}

$report = [ordered]@{
    generated       = "scripts/gen-collection-coverage.ps1"
    reference_lists = $reportLists
    entries         = $reportEntries
}

$json = $report | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($outputPath, $json + "`n", [System.Text.UTF8Encoding]::new($false))

Write-Host "Wrote $outputPath"
Write-Host "  reference entries: $($reportEntries.Count)"
Write-Host "  public class declarations: $($classFile.Count)"
Write-Host "  public fn declarations: $fnCount"
