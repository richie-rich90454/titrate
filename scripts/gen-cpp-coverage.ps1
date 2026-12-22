<#
.SYNOPSIS
    Generate docs/reference/cpp-coverage.json: a curated C++23/STL and Boost
    reference-vs-lib/tt report.

.DESCRIPTION
    GENERATED REPORT - never hand-edit docs/reference/cpp-coverage.json.

    Scans lib/tt/**/*.tr for public declarations (functions, classes,
    interfaces, enums, and public consts), then resolves every entry of the
    curated C++/Boost reference table below against that index. A target is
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
    pwsh scripts/gen-cpp-coverage.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$sourceRoot = Join-Path $workspaceRoot "lib/tt"
$outputPath = Join-Path $workspaceRoot "docs/reference/cpp-coverage.json"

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
# Curated C++23/STL + Boost reference table
# ---------------------------------------------------------------------------
# category, reference, target ("<file-stem>.<declaration>" or ""), status, reason.
# An empty target is always reported as missing, with `reason` explaining why.
$cppEntries = [System.Collections.Generic.List[object]]::new()
function E([string]$category, [string]$reference, [string]$target, [string]$status, [string]$reason) {
    $script:cppEntries.Add([ordered]@{
        category = $category; reference = $reference; target = $target; status = $status; reason = $reason
    })
}

# --- Containers ------------------------------------------------------------
E "Containers" "std::vector" "Vector.Vector" "implemented" "dynamic contiguous sequence"
E "Containers" "std::array" "StaticArray.StaticArray" "implemented" "fixed-size array"
E "Containers" "std::deque" "ArrayDeque.ArrayDeque" "implemented" "double-ended queue"
E "Containers" "std::list" "LinkedList.LinkedList" "implemented" "doubly linked list"
E "Containers" "std::forward_list" "ForwardList.ForwardList" "implemented" "singly linked list"
E "Containers" "std::map" "TreeMap.TreeMap" "implemented" "ordered map"
E "Containers" "std::set" "TreeSet.TreeSet" "implemented" "ordered set"
E "Containers" "std::unordered_map" "HashMap.HashMap" "implemented" "hash map"
E "Containers" "std::unordered_set" "HashSet.HashSet" "implemented" "hash set"
E "Containers" "std::multimap" "MultiMap.MultiMap" "implemented" "duplicate-key map"
E "Containers" "std::multiset" "MultiSet.MultiSet" "implemented" "duplicate-value set"
E "Containers" "std::priority_queue" "PriorityQueue.PriorityQueue" "implemented" "heap-backed queue"
E "Containers" "std::stack" "Stack.Stack" "implemented" "LIFO adapter"
E "Containers" "std::queue" "Queue.Queue" "implemented" "FIFO adapter"
E "Containers" "std::span" "Span.Span" "implemented" "non-owning contiguous view"
E "Containers" "std::bitset" "BitSet.BitSet" "implemented" "fixed-capacity bit set"
E "Containers" "std::pair" "Pair.Pair" "implemented" "two-value tuple"
E "Containers" "std::tuple" "Tuple.Tuple2" "partial" "Tuple2..Tuple4 classes; no variadic tuple"
E "Containers" "std::optional" "Optional.Optional" "implemented" "may-be-empty value"
E "Containers" "std::variant" "Variant.Variant" "implemented" "tagged union"
E "Containers" "std::expected" "ExpectedValue.ExpectedValue" "implemented" "value-or-error"
E "Containers" "std::any" "AnyValue.AnyValue" "implemented" "type-erased value"
E "Containers" "std::string" "StringBuilder.StringBuilder" "partial" "string is a value primitive; StringBuilder is the mutable buffer"
E "Containers" "std::string_view" "StringView.StringView" "implemented" "non-owning string view"

# --- Iterators / ranges ----------------------------------------------------
E "Iterators" "std::iterator_traits" "Iterator.Iterator" "implemented" "iterator interface"
E "Iterators" "std::begin / std::end" "Iterable.iterator" "implemented" "collections expose iterator()"
E "Iterators" "std::next" "Iterator.next" "implemented" "advances and returns the next element"
E "Iterators" "std::distance" "" "missing" "no distance helper over an iterator pair"
E "Iterators" "std::advance" "" "missing" "no advance helper; iterators expose next()"
E "Iterators" "std::reverse_iterator" "ArrayListIterator.ArrayListIterator" "partial" "forward iteration only"
E "Iterators" "std::ranges::views::enumerate" "Iterator.enumerate" "implemented" "index plus element"
E "Iterators" "std::ranges::views::zip" "Iterator.zip" "implemented" "pairs two sequences"
E "Iterators" "std::ranges::views::chain" "Iterator.chain" "implemented" "concatenates sequences"
E "Iterators" "std::ranges::views::cycle" "ItertoolsSeq.cycle" "implemented" "repeats a sequence"
E "Iterators" "std::ranges::views::take" "Itertools.takewhile" "partial" "take-while predicate, not a count"
E "Iterators" "std::ranges::views::drop" "Itertools.dropwhile" "partial" "drop-while predicate, not a count"
E "Iterators" "std::ranges::views::group_by" "Itertools.groupby" "implemented" "groups adjacent keys"
E "Iterators" "std::ranges::views::repeat" "ItertoolsSeq.repeat" "implemented" "repeats a value"

# --- Algorithms ------------------------------------------------------------
E "Algorithms" "std::sort" "Algorithms.sort" "implemented" "in-place comparison sort"
E "Algorithms" "std::stable_sort" "Algorithms.stableSort" "implemented" "stable merge sort"
E "Algorithms" "std::find" "Algorithms.find" "implemented" "linear search"
E "Algorithms" "std::transform" "Algorithms.transform" "implemented" "maps a function over a sequence"
E "Algorithms" "std::accumulate" "Algorithms.accumulate" "implemented" "left fold"
E "Algorithms" "std::any_of" "Algorithms.anyOf" "implemented" "predicate over a sequence"
E "Algorithms" "std::all_of" "Algorithms.allOf" "implemented" "predicate over a sequence"
E "Algorithms" "std::none_of" "Algorithms.noneOf" "implemented" "predicate over a sequence"
E "Algorithms" "std::count" "Algorithms.count" "implemented" "counts matching elements"
E "Algorithms" "std::min_element" "Algorithms.minElement" "implemented" "smallest element index"
E "Algorithms" "std::max_element" "Algorithms.maxElement" "implemented" "largest element index"
E "Algorithms" "std::lower_bound" "Algorithms.lowerBound" "implemented" "first not-less position"
E "Algorithms" "std::upper_bound" "Algorithms.upperBound" "implemented" "first greater position"
E "Algorithms" "std::unique" "Algorithms.unique" "implemented" "removes adjacent duplicates"
E "Algorithms" "std::reverse" "Algorithms.reverse" "implemented" "reverse in place"
E "Algorithms" "std::iota" "Algorithms.iota" "implemented" "fills an ascending range"
E "Algorithms" "std::fill" "Algorithms.fill" "implemented" "fills with one value"
E "Algorithms" "std::remove" "Algorithms.remove" "implemented" "removes matching elements"
E "Algorithms" "std::replace" "Algorithms.replace" "implemented" "replaces matching elements"
E "Algorithms" "std::for_each" "Algorithms.forEach" "implemented" "applies an action"
E "Algorithms" "std::clamp" "Math.clamp" "implemented" "bounds a value"
E "Algorithms" "std::midpoint" "Math.midpoint" "implemented" "overflow-safe average"
E "Algorithms" "std::gcd" "Math.gcd" "implemented" "greatest common divisor"
E "Algorithms" "std::lcm" "Math.lcm" "implemented" "least common multiple"
E "Algorithms" "std::bit_width" "Bit.bitWidth" "implemented" "minimum bits for the value"
E "Algorithms" "std::bit_ceil" "Bit.bitCeil" "implemented" "smallest power of two not below"
E "Algorithms" "std::bit_floor" "Bit.bitFloor" "implemented" "largest power of two not above"
E "Algorithms" "std::popcount" "Bit.popcount" "implemented" "number of set bits"
E "Algorithms" "std::has_single_bit" "Bit.hasSingleBit" "implemented" "power-of-two test"

# --- Functional ------------------------------------------------------------
E "Functional" "std::function" "Functools.Function" "implemented" "callable wrapper"
E "Functional" "std::bind" "Functools.Bind" "implemented" "partial application"
E "Functional" "std::invoke" "FunctionExt.applyFn" "partial" "plain callable helper; no member-pointer form"
E "Functional" "std::mem_fn" "" "missing" "no member-pointer wrapper"
E "Functional" "std::reference_wrapper" "" "missing" "references are a language feature; no wrapper class"
E "Functional" "std::not_fn" "" "missing" "no negating callable adapter"
E "Functional" "std::placeholders" "" "missing" "bind uses explicit argument order"

# --- Smart pointers --------------------------------------------------------
E "Smart pointers" "std::unique_ptr" "" "missing" "GC-managed objects; no exclusive-ownership pointer"
E "Smart pointers" "std::shared_ptr" "RefCount.RefCount" "partial" "explicit reference-count helper, not a pointer template"
E "Smart pointers" "std::weak_ptr" "WeakRef.WeakRef" "partial" "weak reference slot, not a pointer"
E "Smart pointers" "std::make_unique" "" "missing" "no ownership pointer to construct"
E "Smart pointers" "std::make_shared" "" "missing" "no ownership pointer to construct"
E "Smart pointers" "std::enable_shared_from_this" "" "missing" "no ownership pointer to construct"

# --- Strings, format, regex ------------------------------------------------
E "Strings" "std::format" "Format.sprintf" "implemented" "printf-style formatting"
E "Strings" "std::vformat" "" "missing" "no format-args cursor type"
E "Strings" "std::to_chars" "Integer.toString" "partial" "returns a string; no char-buffer writer"
E "Strings" "std::from_chars" "Integer.parseInt" "partial" "throws instead of returning a pointer and error code"
E "Strings" "std::stoi" "Integer.parseInt" "implemented" "string to int"
E "Strings" "std::stod" "Double.parseDouble" "implemented" "string to double"
E "Strings" "std::regex" "Regex.Regex" "implemented" "regular-expression engine"
E "Strings" "std::regex_match" "Regex.fullmatch" "implemented" "whole-input match"
E "Strings" "std::regex_search" "Regex.find" "implemented" "first match anywhere"
E "Strings" "std::regex_replace" "Regex.replaceAll" "implemented" "replaces every match"
E "Strings" "std::smatch" "Match.Match" "implemented" "match result object"

# --- Iostream and filesystem ----------------------------------------------
E "Iostream" "std::cout" "IO.print" "partial" "string output helper, no stream object"
E "Iostream" "std::cin" "IO.readLine" "partial" "line-oriented, no stream object"
E "Iostream" "std::ifstream" "FileReader.FileReader" "implemented" "buffered input stream"
E "Iostream" "std::ofstream" "FileWriter.FileWriter" "implemented" "buffered output stream"
E "Iostream" "std::fstream" "File.File" "implemented" "read/write file handle"
E "Filesystem" "std::filesystem::path" "Path.Path" "implemented" "path value type"
E "Filesystem" "std::filesystem::exists" "Path.exists" "implemented" "existence test"
E "Filesystem" "std::filesystem::create_directory" "Os.mkdir" "implemented" "creates a directory"
E "Filesystem" "std::filesystem::remove" "Os.remove" "implemented" "removes a file"
E "Filesystem" "std::filesystem::rename" "Os.rename" "implemented" "renames a path"
E "Filesystem" "std::filesystem::directory_iterator" "Directory.Directory" "partial" "directory handle; listing is the main use"
E "Filesystem" "std::filesystem::absolute" "Path.absolutePath" "implemented" "absolute path"

# --- Chrono ----------------------------------------------------------------
E "Chrono" "std::chrono::duration" "Duration.Duration" "implemented" "duration value"
E "Chrono" "std::chrono::time_point" "DateTime.DateTime" "partial" "calendar time point, not a clock-relative instant"
E "Chrono" "std::chrono::steady_clock" "Time.monotonic" "implemented" "monotonic seconds"
E "Chrono" "std::chrono::system_clock" "Time.epochSeconds" "partial" "returns double seconds, not a time_point"
E "Chrono" "std::chrono::high_resolution_clock" "Stopwatch.Stopwatch" "implemented" "elapsed-time measurement"
E "Chrono" "std::this_thread::sleep_for" "Thread.sleep" "implemented" "sleeps for milliseconds"

# --- Random ----------------------------------------------------------------
E "Random" "std::mt19937" "Prng.MT19937" "implemented" "Mersenne Twister engine"
E "Random" "std::uniform_int_distribution" "Random.nextInt" "implemented" "uniform integers"
E "Random" "std::uniform_real_distribution" "Random.nextDouble" "implemented" "uniform doubles"
E "Random" "std::normal_distribution" "Random.nextGaussian" "implemented" "normal deviates"
E "Random" "std::shuffle" "Sampling.shuffle" "implemented" "in-place shuffle"

# --- Math and complex ------------------------------------------------------
E "Math" "std::complex" "Complex.Complex" "implemented" "complex number"
E "Math" "std::sqrt" "MathAdvanced.sqrt" "implemented" "square root"
E "Math" "std::sin" "MathTrig.sin" "implemented" "sine"
E "Math" "std::numeric_limits<double>::max" "NumericLimits.DOUBLE_MAX" "implemented" "largest finite double"
E "Math" "std::lerp" "Math.lerp" "implemented" "linear interpolation"
E "Math" "std::signbit" "NumericLimits.signbit" "implemented" "sign-bit test"

# --- Concurrency -----------------------------------------------------------
E "Concurrency" "std::thread" "Thread.Thread" "implemented" "thread handle"
E "Concurrency" "std::jthread" "StopToken.StopToken" "partial" "stop token is separate from the thread handle"
E "Concurrency" "std::mutex" "Mutex.Mutex" "implemented" "mutual exclusion"
E "Concurrency" "std::recursive_mutex" "RecursiveMutex.RecursiveMutex" "implemented" "reentrant mutex"
E "Concurrency" "std::shared_mutex" "SharedMutex.SharedMutex" "implemented" "reader/writer mutex"
E "Concurrency" "std::lock_guard" "LockGuard.LockGuard" "implemented" "scoped lock"
E "Concurrency" "std::condition_variable" "ConditionVariable.ConditionVariable" "implemented" "condition variable"
E "Concurrency" "std::atomic<int>" "Atomic.AtomicInt" "implemented" "atomic integer"
E "Concurrency" "std::atomic<long>" "Atomic.AtomicLong" "implemented" "atomic 64-bit integer"
E "Concurrency" "std::memory_order" "" "missing" "atomics expose no ordering parameter"
E "Concurrency" "std::future" "Future.Future" "implemented" "asynchronous result"
E "Concurrency" "std::promise" "Promise.Promise" "implemented" "result producer"
E "Concurrency" "std::async" "Task.Task" "partial" "task handle; no launch policy"
E "Concurrency" "std::thread_local" "ThreadLocal.ThreadLocal" "implemented" "thread-local storage"
E "Concurrency" "std::once_flag" "OnceFlag.OnceFlag" "implemented" "one-time init flag"
E "Concurrency" "std::call_once" "OnceFlag.callOnce" "implemented" "runs once"
E "Concurrency" "std::latch" "Latch.Latch" "implemented" "count-down latch"
E "Concurrency" "std::barrier" "Barrier.Barrier" "implemented" "reusable barrier"
E "Concurrency" "std::counting_semaphore" "Semaphore.Semaphore" "implemented" "counting semaphore"
E "Concurrency" "std::execution::par" "ExecutionPolicy.ExecutionPolicy" "implemented" "parallel execution policy"

# --- Boost ----------------------------------------------------------------
E "Boost" "boost::optional" "Optional.Optional" "implemented" "same as std::optional"
E "Boost" "boost::variant" "Variant.Variant" "implemented" "same as std::variant"
E "Boost" "boost::any" "AnyValue.AnyValue" "implemented" "same as std::any"
E "Boost" "boost::regex" "Regex.Regex" "implemented" "regular expressions"
E "Boost" "boost::filesystem" "Path.Path" "implemented" "path operations"
E "Boost" "boost::shared_ptr" "RefCount.RefCount" "partial" "explicit reference-count helper, not a pointer template"
E "Boost" "boost::container::flat_map" "FlatMap.FlatMap" "implemented" "sorted contiguous map"
E "Boost" "boost::multi_index_container" "MultiIndex.MultiIndex" "implemented" "multi-index container"
E "Boost" "boost::circular_buffer" "RingBuffer.RingBuffer" "implemented" "fixed-capacity ring buffer"
E "Boost" "boost::intrusive::list" "IntrusiveList.IntrusiveList" "implemented" "intrusive linked list"
E "Boost" "boost::lockfree::queue" "LockFreeQueue.MPSCRingBuffer" "partial" "MPSC ring buffer, not a generic lock-free queue"
E "Boost" "boost::chrono" "Duration.Duration" "implemented" "duration value"
E "Boost" "boost::random" "Random.Random" "implemented" "random engine and distributions"
E "Boost" "boost::thread" "Thread.Thread" "implemented" "thread handle"

# ---------------------------------------------------------------------------
# Resolve entries
# ---------------------------------------------------------------------------

$categoryOrder = [System.Collections.Generic.List[string]]::new()
$categoryStats = @{}
$statusCounts = [ordered]@{ implemented = 0; partial = 0; missing = 0 }
$resolvedEntries = [System.Collections.Generic.List[object]]::new()

foreach ($entry in $cppEntries) {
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
    generated     = "scripts/gen-cpp-coverage.ps1"
    source        = "C++23 standard library (STL) plus selected Boost libraries"
    scope         = "Curated subset: only APIs that were actually compared against lib/tt. Not a full C++ or Boost surface audit."
    disclaimer    = "Source-presence comparison with per-entry semantic notes. 'implemented' does not imply tests, backend parity, or byte-for-byte C++ equivalence; 'partial' and 'missing' name the difference."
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
