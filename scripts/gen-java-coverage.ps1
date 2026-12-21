<#
.SYNOPSIS
    Generate docs/java-coverage.json: a curated Java SE reference-vs-lib/tt report.

.DESCRIPTION
    GENERATED REPORT - never hand-edit docs/java-coverage.json.

    Scans lib/tt/**/*.tr for public declarations (plus interface members, which
    are public without the keyword), then resolves every entry of the curated
    Java reference table below against that index. A target is written as
    "<file-stem>.<declaration>" so same-named declarations in different files
    stay distinct.

    Statuses: implemented, partial, missing. "implemented" and "partial" are
    asserted only for entries that were actually compared; a target that no
    longer resolves is downgraded to "missing" instead of being claimed.
    This is a source-presence report, not proof of behavioral parity or tests.

    Only APIs that were actually compared are listed. To compare another API,
    add it to $javaEntries and rerun.

.EXAMPLE
    pwsh scripts/gen-java-coverage.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"

$workspaceRoot = Split-Path -Parent $PSScriptRoot
$sourceRoot = Join-Path $workspaceRoot "lib/tt"
$outputPath = Join-Path $workspaceRoot "docs/java-coverage.json"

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

$declarations = @{}
$containerDeclaration = [regex]'^\s*(?:public\s+)?(?<kind>interface|class|enum)\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'
$fnDeclaration = [regex]'^\s*(?<access>public\s+|private\s+)?fn\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)'

foreach ($relative in $relativePaths) {
    $stem = [System.IO.Path]::GetFileNameWithoutExtension($relative)
    $stack = [System.Collections.Generic.List[object]]::new()
    $depth = 0
    foreach ($rawLine in [System.IO.File]::ReadLines((Join-Path $sourceRoot $relative))) {
        # Strip comments and string/char literals before brace counting.
        $line = $rawLine -replace '//.*$', ''
        $line = $line -replace '"(?:\\.|[^"\\])*"', '""'
        $line = $line -replace "'(?:\\.|[^'\\])*'", "''"

        $container = $containerDeclaration.Match($line)
        if ($container.Success) {
            $stack.Add([ordered]@{ kind = $container.Groups["kind"].Value; depth = $depth })
        }

        $fn = $fnDeclaration.Match($line)
        if ($fn.Success) {
            $inInterface = $stack.Count -gt 0 -and $stack[$stack.Count - 1].kind -eq "interface"
            $isPublic = $fn.Groups["access"].Value.Trim() -eq "public"
            if ($isPublic -or $inInterface) {
                $key = "$stem.$($fn.Groups["name"].Value)"
                if (-not $declarations.ContainsKey($key)) {
                    $declarations[$key] = "lib/tt/$relative"
                }
            }
        }

        $depth += ($line.ToCharArray() | Where-Object { $_ -eq '{' }).Count
        $depth -= ($line.ToCharArray() | Where-Object { $_ -eq '}' }).Count
        while ($stack.Count -gt 0 -and $depth -le $stack[$stack.Count - 1].depth) {
            $stack.RemoveAt($stack.Count - 1)
        }
    }
}

# ---------------------------------------------------------------------------
# Curated Java SE reference table
# ---------------------------------------------------------------------------
# class, name, target ("<file-stem>.<declaration>" or ""), status, reason.
# An empty target is always reported as missing, with `reason` explaining why.
$javaEntries = [System.Collections.Generic.List[object]]::new()
function E([string]$class, [string]$name, [string]$target, [string]$status, [string]$reason) {
    $script:javaEntries.Add([ordered]@{
        class = $class; name = $name; target = $target; status = $status; reason = $reason
    })
}

# --- java.util.ArrayList ---------------------------------------------------
E "java.util.ArrayList" "add(E)"                 "ArrayList.add"            "implemented" "appends one element"
E "java.util.ArrayList" "add(int,E)"             "ArrayList.add"            "implemented" "overload inserts at an index"
E "java.util.ArrayList" "get(int)"               "ArrayList.get"            "implemented" "indexed read"
E "java.util.ArrayList" "set(int,E)"             "ArrayList.set"            "implemented" "indexed write"
E "java.util.ArrayList" "remove(int)"            "ArrayList.remove"         "implemented" "removes by index and returns the element"
E "java.util.ArrayList" "remove(Object)" "ArrayList.remove" "implemented" "removes the first equal element and returns true; a non-index argument falls through to the .tr overload"
E "java.util.ArrayList" "size()"                 "ArrayList.size"           "implemented" "element count"
E "java.util.ArrayList" "isEmpty()"              "ArrayList.isEmpty"        "implemented" "size == 0"
E "java.util.ArrayList" "contains(Object)"       "ArrayList.contains"       "implemented" "linear search"
E "java.util.ArrayList" "indexOf(Object)"        "ArrayList.indexOf"        "implemented" "first match or -1"
E "java.util.ArrayList" "lastIndexOf(Object)"    "ArrayList.lastIndexOf"    "implemented" "last match or -1"
E "java.util.ArrayList" "clear()"                "ArrayList.clear"          "implemented" "drops all elements"
E "java.util.ArrayList" "addAll(Collection)"     "ArrayList.addAll"         "implemented" "appends another list"
E "java.util.ArrayList" "removeAll(Collection)"  "ArrayList.removeAll"      "implemented" "removes elements present in the other list"
E "java.util.ArrayList" "retainAll(Collection)"  "ArrayList.retainAll"      "implemented" "keeps only elements present in the other list"
E "java.util.ArrayList" "containsAll(Collection)" "ArrayList.containsAll"  "implemented" "subset check"
E "java.util.ArrayList" "subList(int,int)"       "ArrayList.subList"        "implemented" "copy of a range"
E "java.util.ArrayList" "sort(Comparator)"       "ArrayList.sortWith"       "implemented" "generic comparator sort via the top-level sortWith; a same-name instance overload resolves to the native sort()"
E "java.util.ArrayList" "iterator()"             "ArrayList.iterator"       "implemented" "returns ArrayListIterator"
E "java.util.ArrayList" "forEach(Consumer)"      "ArrayList.forEach"        "implemented" "callback per element"
E "java.util.ArrayList" "clone()"                "ArrayList.clone"          "implemented" "shallow copy"
E "java.util.ArrayList" "ensureCapacity(int)"    "ArrayList.ensureCapacity" "implemented" "reserves capacity"
E "java.util.ArrayList" "trimToSize()"           "ArrayList.trimToSize"     "implemented" "releases spare capacity"
E "java.util.ArrayList" "toArray()" "ArrayList.toArray" "implemented" "native ArrayList.toArray returns the elements; lib/tt declares the same operation"
E "java.util.ArrayList" "equals(Object)" "ArrayList.equals" "implemented" "element-wise comparison in order"

# --- java.util.LinkedList --------------------------------------------------
E "java.util.LinkedList" "addFirst(E)"           "LinkedList.addFirst"      "implemented" "prepend"
E "java.util.LinkedList" "addLast(E)"            "LinkedList.addLast"       "implemented" "append"
E "java.util.LinkedList" "removeFirst()"         "LinkedList.removeFirst"   "implemented" "pop from front"
E "java.util.LinkedList" "removeLast()"          "LinkedList.removeLast"    "implemented" "pop from back"
E "java.util.LinkedList" "getFirst()"            "LinkedList.getFirst"      "implemented" "front read"
E "java.util.LinkedList" "getLast()"             "LinkedList.getLast"       "implemented" "back read"
E "java.util.LinkedList" "get(int)"              "LinkedList.get"           "implemented" "indexed read"
E "java.util.LinkedList" "add(int,E)"            "LinkedList.add"           "implemented" "insert at index"
E "java.util.LinkedList" "remove(int)"           "LinkedList.remove"        "implemented" "remove at index"
E "java.util.LinkedList" "indexOf(Object)"       "LinkedList.indexOf"       "implemented" "first match or -1"
E "java.util.LinkedList" "contains(Object)"      "LinkedList.contains"      "implemented" "linear search"
E "java.util.LinkedList" "size()"                "LinkedList.size"          "implemented" "element count"
E "java.util.LinkedList" "isEmpty()"             "LinkedList.isEmpty"       "implemented" "size == 0"
E "java.util.LinkedList" "toArray()"             "LinkedList.toArray"       "implemented" "returns ArrayList<E>, the stdlib's canonical array/sequence type; E[] is not a language type (matches the ArrayList.toArray mapping)"
E "java.util.LinkedList" "clear()"               "LinkedList.clear"         "implemented" "drops all nodes"
E "java.util.LinkedList" "removeIf(Predicate)"   "LinkedList.removeIf"      "implemented" "removes matching elements"
E "java.util.LinkedList" "sort(Comparator)"      "LinkedList.sort"          "implemented" "comparator sort"
E "java.util.LinkedList" "peek()"                "LinkedList.peek"          "implemented" "front element or null"
E "java.util.LinkedList" "push(E)" "LinkedList.push" "implemented" "prepends via addFirst"
E "java.util.LinkedList" "pop()" "LinkedList.pop" "implemented" "removes the front element; null when empty"
E "java.util.LinkedList" "poll()" "LinkedList.poll" "implemented" "removes the front element; null when empty"
E "java.util.LinkedList" "offer(E)" "LinkedList.offer" "implemented" "appends via addLast"
E "java.util.LinkedList" "descendingIterator()" "LinkedList.descendingIterator" "implemented" "lazy node-walking iterator from the tail"

# --- java.util.HashMap -----------------------------------------------------
E "java.util.HashMap" "put(K,V)"                 "HashMap.put"              "implemented" "insert or overwrite"
E "java.util.HashMap" "get(Object)"              "HashMap.get"              "implemented" "value or null"
E "java.util.HashMap" "remove(Object)"           "HashMap.remove"           "implemented" "removes and returns the previous value (null when absent)"
E "java.util.HashMap" "containsKey(Object)"      "HashMap.containsKey"      "implemented" "key test"
E "java.util.HashMap" "containsValue(Object)"    "HashMap.containsValue"    "implemented" "linear value scan"
E "java.util.HashMap" "size()"                   "HashMap.size"             "implemented" "entry count"
E "java.util.HashMap" "isEmpty()"                "HashMap.isEmpty"          "implemented" "size == 0"
E "java.util.HashMap" "clear()"                  "HashMap.clear"            "implemented" "drops all entries"
E "java.util.HashMap" "keySet()"                 "HashMap.keySet"           "implemented" "live KeySetView backed by the map; the VM's native HashMap reaches the .tr method through a subclass"
E "java.util.HashMap" "values()"                 "HashMap.valuesView"       "implemented" "live ValuesView backed by the map; values() remains the snapshot"
E "java.util.HashMap" "entrySet()"               "HashMap.entrySet"         "implemented" "live EntrySetView of Pair entries; entries() remains the tuple snapshot"
E "java.util.HashMap" "putIfAbsent(K,V)"         "HashMap.putIfAbsent"      "implemented" "inserts only when absent"
E "java.util.HashMap" "computeIfAbsent(K,Function)" "HashMap.computeIfAbsent" "implemented" "lazily inserts a computed value"
E "java.util.HashMap" "computeIfPresent(K,BiFunction)" "HashMap.computeIfPresent" "implemented" "remaps an existing value; a null result removes the entry"
E "java.util.HashMap" "compute(K,BiFunction)" "HashMap.compute" "implemented" "remaps or creates the entry; a null result removes it"
E "java.util.HashMap" "merge(K,V,BiFunction)"    "HashMap.merge"            "implemented" "inserts or remaps"
E "java.util.HashMap" "getOrDefault(Object,V)"   "HashMap.getOrDefault"     "implemented" "fallback value"
E "java.util.HashMap" "replace(K,V)"             "HashMap.replace"          "implemented" "returns the previous value"
E "java.util.HashMap" "replaceAll(BiFunction)" "HashMap.replaceAll" "implemented" "remaps every value in place"
E "java.util.HashMap" "forEach(BiConsumer)"      "HashMap.forEach"          "implemented" "callback per entry"
E "java.util.HashMap" "clone()"                  "HashMap.clone"            "implemented" "shallow copy"
E "java.util.HashMap" "equals(Object)" "HashMap.equals" "implemented" "same keys mapped to equal values"

# --- java.util.HashSet -----------------------------------------------------
E "java.util.HashSet" "add(E)"                   "HashSet.add"              "implemented" "returns true when newly inserted"
E "java.util.HashSet" "remove(Object)"           "HashSet.remove"           "implemented" "returns true when present"
E "java.util.HashSet" "contains(Object)"         "HashSet.contains"         "implemented" "membership test"
E "java.util.HashSet" "size()"                   "HashSet.size"             "implemented" "element count"
E "java.util.HashSet" "isEmpty()"                "HashSet.isEmpty"          "implemented" "size == 0"
E "java.util.HashSet" "clear()"                  "HashSet.clear"            "implemented" "drops all elements"
E "java.util.HashSet" "iterator()"               "HashSet.iterator"         "implemented" "returns ArrayListIterator"
E "java.util.HashSet" "toArray()"                "HashSet.toArrayList"      "implemented" "returns ArrayList<E>, the stdlib's canonical array/sequence type; E[] is not a language type"
E "java.util.HashSet" "addAll(Collection)" "HashSet.addAll" "implemented" "mutates the set; true when it changed"
E "java.util.HashSet" "removeAll(Collection)" "HashSet.removeAll" "implemented" "mutates the set; true when it changed"
E "java.util.HashSet" "retainAll(Collection)" "HashSet.retainAll" "implemented" "mutates the set; true when it changed"
E "java.util.HashSet" "containsAll(Collection)" "HashSet.containsAll" "implemented" "true when every element of other is present"
E "java.util.HashSet" "equals(Object)"           "HashSet.equals"           "implemented" "element-wise comparison"
E "java.util.HashSet" "forEach(Consumer)"        "HashSet.forEach"          "implemented" "callback per element"
E "java.util.HashSet" "clone()"                  "HashSet.clone"            "implemented" "shallow copy"

# --- java.util.TreeMap -----------------------------------------------------
E "java.util.TreeMap" "put(K,V)"                 "TreeMap.put"              "implemented" "insert or overwrite"
E "java.util.TreeMap" "get(Object)"              "TreeMap.get"              "implemented" "value or null"
E "java.util.TreeMap" "remove(Object)"           "TreeMap.removeEntry"      "implemented" "removeEntry returns the removed value (null when absent); remove keeps the boolean form"
E "java.util.TreeMap" "containsKey(Object)"      "TreeMap.containsKey"      "implemented" "key test"
E "java.util.TreeMap" "firstKey()"               "TreeMap.firstKey"         "implemented" "smallest key"
E "java.util.TreeMap" "lastKey()"                "TreeMap.lastKey"          "implemented" "largest key"
E "java.util.TreeMap" "firstEntry()"             "TreeMap.firstEntry"       "implemented" "smallest pair"
E "java.util.TreeMap" "lastEntry()"              "TreeMap.lastEntry"        "implemented" "largest pair"
E "java.util.TreeMap" "ceilingKey(K)"            "TreeMap.ceilingKey"       "implemented" "smallest key >= k"
E "java.util.TreeMap" "floorKey(K)"              "TreeMap.floorKey"         "implemented" "largest key <= k"
E "java.util.TreeMap" "higherKey(K)"             "TreeMap.higherKey"        "implemented" "smallest key > k"
E "java.util.TreeMap" "lowerKey(K)" "TreeMap.lowerKey" "implemented" "greatest key strictly less than k"
E "java.util.TreeMap" "keySet()" "TreeMap.keySet" "implemented" "live KeySetView backed by the map"
E "java.util.TreeMap" "values()" "TreeMap.valuesView" "implemented" "live ValuesView backed by the map; values() remains the snapshot"
E "java.util.TreeMap" "entrySet()" "TreeMap.entrySet" "implemented" "live EntrySetView of Pair entries; entries() remains the snapshot"
E "java.util.TreeMap" "clear()"                  "TreeMap.clear"            "implemented" "drops all nodes"
E "java.util.TreeMap" "size()"                   "TreeMap.size"             "implemented" "entry count"
E "java.util.TreeMap" "isEmpty()"                "TreeMap.isEmpty"          "implemented" "size == 0"
E "java.util.TreeMap" "headMap(K)" "TreeMap.headMap" "implemented" "live SubMapView over keys < K"
E "java.util.TreeMap" "tailMap(K)" "TreeMap.tailMap" "implemented" "live SubMapView over keys >= K"
E "java.util.TreeMap" "subMap(K,K)" "TreeMap.subMap" "implemented" "live SubMapView over [from, to)"
E "java.util.TreeMap" "pollFirstEntry()" "TreeMap.pollFirstEntry" "implemented" "removes and returns the lowest entry"
E "java.util.TreeMap" "pollLastEntry()" "TreeMap.pollLastEntry" "implemented" "removes and returns the highest entry"
E "java.util.TreeMap" "comparator()" "TreeMap.comparator" "implemented" "returns the ordering function"
E "java.util.TreeMap" "descendingMap()" "TreeMap.descendingMap" "implemented" "live reversed SubMapView"

# --- java.util.Iterator ----------------------------------------------------
E "java.util.Iterator" "hasNext()"               "Iterator.hasNext"         "implemented" "interface member"
E "java.util.Iterator" "next()"                  "Iterator.next"            "implemented" "interface member"
E "java.util.Iterator" "forEachRemaining(Consumer)" "Iterator.forEachRemaining" "implemented" "interface default body"
E "java.util.Iterator" "remove()"                "Iterator.remove"         "implemented" "ArrayListIterator.remove removes the last returned element"

# --- java.lang.String ------------------------------------------------------
E "java.lang.String" "length()"                  "String.length"            "implemented" "character count"
E "java.lang.String" "charAt(int)"               "String.charAt"            "implemented" "single character as string"
E "java.lang.String" "concat(String)"            "String.concat"            "implemented" "concatenation"
E "java.lang.String" "toUpperCase()"             "String.toUpperCase"       "implemented" "case conversion"
E "java.lang.String" "toLowerCase()"             "String.toLowerCase"       "implemented" "case conversion"
E "java.lang.String" "replace(CharSequence,CharSequence)" "String.replace"   "implemented" "literal replacement"
E "java.lang.String" "isEmpty()"                 "String.isEmpty"           "implemented" "length == 0"
E "java.lang.String" "isBlank()"                 "String.isBlank"           "implemented" "whitespace-only test"
E "java.lang.String" "repeat(int)"               "String.repeat"            "implemented" "repetition"
E "java.lang.String" "toCharArray()"             "String.toCharArray"       "implemented" "characters as ArrayList"
E "java.lang.String" "substring(int)"            "String.substring"         "implemented" "one-argument overload"
E "java.lang.String" "substring(int,int)"        "String.substring"         "implemented" "range overload"
E "java.lang.String" "indexOf(int)"              "String.indexOfChar"       "implemented" "indexOfChar searches a code point; same-arity overloads cannot dispatch on type"
E "java.lang.String" "indexOf(String)"           "String.indexOf"           "implemented" "first match"
E "java.lang.String" "indexOf(String,int)"       "String.indexOf"           "implemented" "search from an offset"
E "java.lang.String" "lastIndexOf(String)"       "String.lastIndexOf"       "implemented" "last match"
E "java.lang.String" "startsWith(String)"        "String.startsWith"        "implemented" "prefix test"
E "java.lang.String" "endsWith(String)"          "String.endsWith"          "implemented" "suffix test"
E "java.lang.String" "trim()"                    "String.trim"              "implemented" "drops leading/trailing whitespace"
E "java.lang.String" "split(String)"             "String.split"             "implemented" "literal delimiter"
E "java.lang.String" "split(String,int)"         "String.splitWithLimit"    "implemented" "bounded split"
E "java.lang.String" "join(CharSequence,CharSequence...)" "String.join"      "implemented" "delimiter join"
E "java.lang.String" "format(String,Object...)"  "String.format"            "implemented" "template formatting"
E "java.lang.String" "contains(CharSequence)"    "String.contains"          "implemented" "substring test"
E "java.lang.String" "compareTo(String)"         "String.compareTo"         "implemented" "lexicographic order"
E "java.lang.String" "strip()"                   "String.strip"             "implemented" "Unicode-aware trim"
E "java.lang.String" "stripLeading()"            "String.stripLeft"         "implemented" "left trim"
E "java.lang.String" "stripTrailing()"           "String.stripRight"        "implemented" "right trim"
E "java.lang.String" "lines()"                   "String.lines"             "implemented" "line list"
E "java.lang.String" "indent(int)"               "String.indent"            "implemented" "prefix each line"
E "java.lang.String" "equals(Object)" "String.equals" "implemented" "value equality; false for non-strings"
E "java.lang.String" "equalsIgnoreCase(String)" "String.equalsIgnoreCase" "implemented" "lower-cased comparison"
E "java.lang.String" "hashCode()" "String.hashCode" "implemented" "Java 31-multiplier hash"
E "java.lang.String" "matches(String)" "String.matches" "implemented" "whole-string regex via Regex_match"
E "java.lang.String" "replaceAll(String,String)" "String.replaceAll" "implemented" "regex replacement via Regex_replace"
E "java.lang.String" "replaceFirst(String,String)" "String.replaceFirst"    "implemented" "replaces the first regex match via Regex_find"
E "java.lang.String" "valueOf(Object)" "String.valueOf" "implemented" "string form; null becomes null"
E "java.lang.String" "chars()"                   "String.charsIterator"     "implemented" "lazy Iterator<int> over UTF-16 code units; Iterator is the Stream-like type here"
E "java.lang.String" "codePointAt(int)" "String.codePointAt" "implemented" "code unit at index"
E "java.lang.String" "getBytes()"                "String.getBytes"          "implemented" "returns ArrayList<int> of UTF-8 bytes; byte[] is not a language type, so bytes are the stdlib's int sequence"
E "java.lang.String" "compareToIgnoreCase(String)" "String.compareToIgnoreCase" "implemented" "lower-cased lexicographic order"
E "java.lang.String" "intern()"                  "String.intern"            "implemented" "module-level pool; Titrate strings already compare by value"

# --- java.lang.StringBuilder ----------------------------------------------
E "java.lang.StringBuilder" "append(String)"     "StringBuilder.append"     "implemented" "append a string"
E "java.lang.StringBuilder" "append(char)"       "StringBuilder.appendChar" "implemented" "append a character"
E "java.lang.StringBuilder" "append(int)"        "StringBuilder.appendInt"  "implemented" "append an integer"
E "java.lang.StringBuilder" "append(double)"     "StringBuilder.appendDouble" "implemented" "append a double"
E "java.lang.StringBuilder" "insert(int,String)" "StringBuilder.insert"     "implemented" "insert at index"
E "java.lang.StringBuilder" "deleteCharAt(int)"  "StringBuilder.deleteCharAt" "implemented" "remove one character"
E "java.lang.StringBuilder" "delete(int,int)"    "StringBuilder.delete"     "implemented" "remove a range"
E "java.lang.StringBuilder" "replace(int,int,String)" "StringBuilder.replace" "implemented" "replace a range"
E "java.lang.StringBuilder" "reverse()"          "StringBuilder.reverse"    "implemented" "reverse contents"
E "java.lang.StringBuilder" "length()"           "StringBuilder.length"     "implemented" "character count"
E "java.lang.StringBuilder" "charAt(int)"        "StringBuilder.charAt"     "implemented" "returns the UTF-16 code unit as a char and throws on out-of-range"
E "java.lang.StringBuilder" "substring(int,int)" "StringBuilder.substring"  "implemented" "range copy"
E "java.lang.StringBuilder" "toString()"         "StringBuilder.toString"   "implemented" "materializes the buffer"
E "java.lang.StringBuilder" "indexOf(String)"    "StringBuilder.indexOf"    "implemented" "searches the materialized buffer"
E "java.lang.StringBuilder" "setCharAt(int,char)" "StringBuilder.setCharAt"  "implemented" "replaces one character"
E "java.lang.StringBuilder" "capacity()"         "StringBuilder.capacity"   "implemented" "tracks a capacity of at least 16 and the current length; ensureCapacity raises it"
E "java.lang.StringBuilder" "setLength(int)"     "StringBuilder.setLength"  "implemented" "truncates or pads with NUL characters"

# --- java.lang.Optional ----------------------------------------------------
E "java.lang.Optional" "empty()"                 "Optional.empty"           "implemented" "empty factory"
E "java.lang.Optional" "of(T)"                   "Optional.of"              "implemented" "present factory"
E "java.lang.Optional" "ofNullable(T)"           "Optional.ofNullable"      "implemented" "null becomes empty"
E "java.lang.Optional" "isPresent()"             "Optional.isPresent"       "implemented" "presence test"
E "java.lang.Optional" "isEmpty()"               "Optional.isEmpty"         "implemented" "absence test"
E "java.lang.Optional" "get()"                   "Optional.get"             "implemented" "value or throw"
E "java.lang.Optional" "orElse(T)"               "Optional.orElse"          "implemented" "fallback value"
E "java.lang.Optional" "orElseGet(Supplier)"     "Optional.orElseGet"       "implemented" "fallback supplier"
E "java.lang.Optional" "orElseThrow()"           "Optional.orElseThrow"     "implemented" "value or throw NoSuchElement"
E "java.lang.Optional" "or(Supplier)"            "Optional.or"              "implemented" "fallback Optional"
E "java.lang.Optional" "map(Function)"           "Optional.map"             "implemented" "transform when present"
E "java.lang.Optional" "flatMap(Function)"       "Optional.flatMap"         "implemented" "transform to Optional"
E "java.lang.Optional" "filter(Predicate)"       "Optional.filter"          "implemented" "keep when predicate holds"
E "java.lang.Optional" "ifPresent(Consumer)"     "Optional.ifPresent"       "implemented" "callback when present"
E "java.lang.Optional" "ifPresentOrElse(Consumer,Runnable)" "Optional.ifPresentOrElse" "implemented" "two-branch callback"
E "java.lang.Optional" "equals(Object)"          "Optional.equals"          "implemented" "value comparison"
E "java.lang.Optional" "toString()"              "Optional.toString"        "implemented" "debug rendering"
E "java.lang.Optional" "stream()" "Optional.stream" "implemented" "single-element Iterator view; Iterator provides map/filter/reduce"
E "java.lang.Optional" "hashCode()" "Optional.hashCode" "implemented" "0 when empty, otherwise the universal valueHash (31-multiplier hash of the value's string form); equality is the language ==, and equal values never cross runtime types, so they stringify equally and hash equally"

# --- java.lang.Integer -----------------------------------------------------
E "java.lang.Integer" "parseInt(String)"         "Integer.parseInt"         "implemented" "decimal parse"
E "java.lang.Integer" "parseInt(String,int)"     "Integer.parseInt"         "implemented" "manual radix 2..36 parse"
E "java.lang.Integer" "toString(int)"            "Integer.toString"         "implemented" "decimal render"
E "java.lang.Integer" "MAX_VALUE"                "Integer.MAX_VALUE"        "implemented" "constant"
E "java.lang.Integer" "MIN_VALUE"                "Integer.MIN_VALUE"        "implemented" "constant"
E "java.lang.Integer" "compare(int,int)"         "Integer.compare"          "implemented" "ordering"
E "java.lang.Integer" "max(int,int)"             "Integer.max"              "implemented" "maximum"
E "java.lang.Integer" "min(int,int)"             "Integer.min"              "implemented" "minimum"
E "java.lang.Integer" "toHexString(int)"         "Integer.toHexString"      "implemented" "hex render"
E "java.lang.Integer" "toBinaryString(int)"      "Integer.toBinaryString"   "implemented" "binary render"
E "java.lang.Integer" "toOctalString(int)"       "Integer.toOctalString"    "implemented" "octal render"
E "java.lang.Integer" "bitCount(int)"            "Integer.bitCount"         "implemented" "population count"
E "java.lang.Integer" "highestOneBit(int)"       "Integer.highestOneBit"    "implemented" "top bit"
E "java.lang.Integer" "lowestOneBit(int)"        "Integer.lowestOneBit"     "implemented" "bottom bit"
E "java.lang.Integer" "numberOfLeadingZeros(int)" "Integer.numberOfLeadingZeros" "implemented" "leading zeros"
E "java.lang.Integer" "numberOfTrailingZeros(int)" "Integer.numberOfTrailingZeros" "implemented" "trailing zeros"
E "java.lang.Integer" "signum(int)"              "Integer.signum"           "implemented" "sign"
E "java.lang.Integer" "reverse(int)"             "Integer.reverse"          "implemented" "bit reversal"
E "java.lang.Integer" "rotateLeft(int,int)"      "Integer.rotateLeft"       "implemented" "left rotation"
E "java.lang.Integer" "rotateRight(int,int)"     "Integer.rotateRight"      "implemented" "right rotation"
E "java.lang.Integer" "sum(int,int)"             "Integer.sum"              "implemented" "a + b"
E "java.lang.Integer" "valueOf(int)"             "Integer.valueOf"          "implemented" "identity for primitive int; the String overload parses"

# --- java.lang.Character ---------------------------------------------------
E "java.lang.Character" "toString(char)"         "Character.toString"       "implemented" "single-character string"
E "java.lang.Character" "isDigit(char)"          "Character.isDigit"        "implemented" "digit test"
E "java.lang.Character" "isLetter(char)"         "Character.isLetter"       "implemented" "letter test"
E "java.lang.Character" "isWhitespace(char)"     "Character.isWhitespace"   "implemented" "whitespace test"
E "java.lang.Character" "isUpperCase(char)"      "Character.isUpperCase"    "implemented" "upper-case test"
E "java.lang.Character" "isLowerCase(char)"      "Character.isLowerCase"    "implemented" "lower-case test"
E "java.lang.Character" "toUpperCase(char)"      "Character.toUpperCase"    "implemented" "case conversion"
E "java.lang.Character" "toLowerCase(char)"      "Character.toLowerCase"    "implemented" "case conversion"
E "java.lang.Character" "getNumericValue(char)"  "Character.getNumericValue" "implemented" "digit value"
E "java.lang.Character" "isAlphabetic(char)"     "Character.isAlphabetic"   "implemented" "alphabetic test"
E "java.lang.Character" "isISOControl(char)"     "Character.isISOControl"   "implemented" "control test"
E "java.lang.Character" "compare(char,char)"     "Character.compare"        "implemented" "orders by code point"
E "java.lang.Character" "isJavaIdentifierStart(char)" "Character.isJavaIdentifierStart" "implemented" "letter, underscore, or dollar"
E "java.lang.Character" "codePointAt(char[],int)" "Character.codePointAtString" "implemented" "string overload is the char[] equivalent; same-arity overloads cannot dispatch on type"

# --- java.io.File ----------------------------------------------------------
E "java.io.File" "getPath()"                     "File.getPath"             "implemented" "stored path"
E "java.io.File" "exists()"                      "File.exists"              "implemented" "filesystem test"
E "java.io.File" "length()"                      "File.length"              "implemented" "byte length"
E "java.io.File" "delete()"                      "File.delete"              "implemented" "removes the file"
E "java.io.File" "renameTo(File)"                "File.renameTo"            "implemented" "renames the file"
E "java.io.File" "isFile()"                      "File.isFile"              "implemented" "regular-file test"
E "java.io.File" "isDirectory()"                 "File.isDirectory"         "implemented" "directory test"
E "java.io.File" "lastModified()"                "File.lastModified"        "implemented" "mtime"
E "java.io.File" "listFiles()"                   "Directory.listFiles"      "implemented" "covered by Directory.listFiles"
E "java.io.File" "list()"                        "Directory.list"           "implemented" "Directory.list returns ArrayList<string>, the stdlib's canonical array/sequence type; String[] is not a language type"
E "java.io.File" "mkdir()" "File.mkdir" "implemented" "creates the directory; true when created"
E "java.io.File" "getName()" "File.getName" "implemented" "final name component"
E "java.io.File" "getParent()" "File.getParent" "implemented" "parent path string"
E "java.io.File" "getAbsolutePath()" "File.getAbsolutePath" "implemented" "absolute form"
E "java.io.File" "createNewFile()" "File.createNewFile" "implemented" "creates an empty file when absent"
E "java.io.File" "canRead()" "File.canRead" "implemented" "Fs_access(path, 4) permission check"
E "java.io.File" "canWrite()" "File.canWrite" "implemented" "Fs_access(path, 2) permission check"
E "java.io.File" "canExecute()"                  "File.canExecute"          "implemented" "Fs_access(path, 8) permission check"
E "java.io.File" "isHidden()" "File.isHidden" "implemented" "Fs_isHidden: Windows hidden attribute, Unix dot-file"
E "java.io.File" "toPath()"                      "File.toPath"              "implemented" "returns a Path object; the File/Path mutual import is resolved by the module loader"
E "java.io.File" "toURI()"                       "File.toURI"               "implemented" "file:// URI string from the absolute path"
E "java.io.File" "deleteOnExit()"                "File.deleteOnExit"        "implemented" "queued on the Atexit hook, which the VM runs on normal termination (main return or Sys.exit); JVM shutdown hooks likewise skip crash and halt"
E "java.io.File" "setLastModified(long)"         "File.setLastModified"     "implemented" "File_setModified; true when applied"

# --- java.nio.file.Path ----------------------------------------------------
E "java.nio.file.Path" "resolve(Path)"           "Path.resolve"             "implemented" "joins a path"
E "java.nio.file.Path" "relativize(Path)"        "Path.relativize"          "implemented" "relative path"
E "java.nio.file.Path" "normalize()"             "Path.normalize"           "implemented" "collapses . and .."
E "java.nio.file.Path" "getParent()"             "Path.parent"              "implemented" "parent path"
E "java.nio.file.Path" "getFileName()"           "Path.fileName"            "implemented" "last component"
E "java.nio.file.Path" "toAbsolutePath()"        "Path.absolutePath"        "implemented" "absolute form"
E "java.nio.file.Path" "toRealPath()"            "Path.realPath"            "implemented" "canonical form"
E "java.nio.file.Path" "isAbsolute()"            "Path.isAbsolute"          "implemented" "absolute test"
E "java.nio.file.Path" "exists()"                "Path.exists"              "implemented" "filesystem test"
E "java.nio.file.Path" "toString()"              "Path.toString"            "implemented" "path text"
E "java.nio.file.Path" "createDirectory()"       "Path.mkdir"               "implemented" "creates one directory"
E "java.nio.file.Path" "readAllBytes()"          "Path.readAllBytes"        "implemented" "reads the whole file as a fixed Array<int> of bytes"
E "java.nio.file.Path" "write(byte[],OpenOption...)" "Path.writeBytes"      "implemented" "writes an ArrayList<int> of bytes"
E "java.nio.file.Path" "isSymbolicLink()"        "Path.isSymlink"           "implemented" "symlink test"
E "java.nio.file.Path" "size()"                  "Path.fileSize"            "implemented" "byte size"
E "java.nio.file.Path" "resolveSibling(Path)"    "Path.resolveSibling"      "implemented" "joins against the parent path"
E "java.nio.file.Path" "getRoot()" "Path.getRoot" "implemented" "root element or null"
E "java.nio.file.Path" "startsWith(Path)" "Path.startsWith" "implemented" "name-element prefix test"
E "java.nio.file.Path" "endsWith(Path)" "Path.endsWith" "implemented" "name-element suffix test"
E "java.nio.file.Path" "getNameCount()" "Path.getNameCount" "implemented" "number of name elements"
E "java.nio.file.Path" "subpath(int,int)" "Path.subpath" "implemented" "relative slice of name elements"
E "java.nio.file.Path" "toFile()" "Path.toFile" "implemented" "wraps the path in a File"
E "java.nio.file.Path" "toUri()"                 "Path.toUri"               "implemented" "file:// URI from the absolute path"
E "java.nio.file.Path" "iterator()"              "Path.iterator"            "implemented" "iterates name elements as Path objects"
E "java.nio.file.Path" "register(...)"           "Path.register"            "implemented" "register(service, recursive) returns a WatchKey from a WatchService backed by the polling FileWatcher: poll() drains pending events into the key; OS-native watch kinds are not exposed"
E "java.nio.file.Path" "createDirectories()"     "Path.createDirectories"   "implemented" "creates parents via Dir_create"
E "java.nio.file.Path" "delete()"                "Path.delete"              "implemented" "removes a file or empty directory"

# --- java.io.BufferedReader ------------------------------------------------
E "java.io.BufferedReader" "read()"              "BufferedReader.read"      "partial"     "read() is line-oriented (returns the next line as string) and cannot be overloaded by return type; readCodeUnit() returns the next UTF-16 code unit as int (-1 at EOF)"
E "java.io.BufferedReader" "readLine()"          "BufferedReader.readLine"  "implemented" "next line or null"
E "java.io.BufferedReader" "lines()"             "BufferedReader.lines"     "implemented" "all lines as a list"
E "java.io.BufferedReader" "close()"             "BufferedReader.close"     "implemented" "closes the stream"
E "java.io.BufferedReader" "skip(long)"          "BufferedReader.skip"      "implemented" "skips lines, returns count"
E "java.io.BufferedReader" "mark(int)"           "BufferedReader.mark"      "implemented" "records a position"
E "java.io.BufferedReader" "reset()"             "BufferedReader.reset"     "implemented" "returns to the mark"
E "java.io.BufferedReader" "ready()"             "BufferedReader.ready"     "implemented" "true while open"
E "java.io.BufferedReader" "read(char[])"        "BufferedReader.readChars" "implemented" "readChars(buffer, count) fills the buffer and returns the count; readInto is the same operation"
E "java.io.BufferedReader" "markSupported()" "BufferedReader.markSupported" "implemented" "mark/reset are supported"

# ---------------------------------------------------------------------------
# Resolve entries
# ---------------------------------------------------------------------------

$classOrder = [System.Collections.Generic.List[string]]::new()
$classStats = @{}
$statusCounts = [ordered]@{ implemented = 0; partial = 0; missing = 0 }
$resolvedEntries = [System.Collections.Generic.List[object]]::new()

foreach ($entry in $javaEntries) {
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

    if (-not $classStats.ContainsKey($entry.class)) {
        $classOrder.Add($entry.class)
        $classStats[$entry.class] = [ordered]@{
            name = $entry.class; compared = 0; implemented = 0; partial = 0; missing = 0
        }
    }
    $stat = $classStats[$entry.class]
    $stat.compared++
    $stat[$status]++
    $statusCounts[$status]++

    $resolvedEntries.Add([ordered]@{
        class  = $entry.class
        name   = $entry.name
        status = $status
        target = $entry.target
        file   = $file
        reason = $reason
    })
}

$classes = [System.Collections.Generic.List[object]]::new()
foreach ($name in $classOrder) {
    $classes.Add($classStats[$name])
}

$report = [ordered]@{
    generated = "scripts/gen-java-coverage.ps1"
    source    = "Java SE java.util / java.lang / java.io / java.nio.file APIs"
    scope     = "Curated subset: only APIs that were actually compared against lib/tt. Not a full Java SE surface audit."
    summary   = [ordered]@{
        classes     = $classes.Count
        compared    = $resolvedEntries.Count
        implemented = $statusCounts["implemented"]
        partial     = $statusCounts["partial"]
        missing     = $statusCounts["missing"]
    }
    classes   = $classes
    entries   = $resolvedEntries
}

$json = $report | ConvertTo-Json -Depth 6
[System.IO.File]::WriteAllText($outputPath, $json + "`n", [System.Text.UTF8Encoding]::new($false))

Write-Host "Wrote $outputPath"
Write-Host "  Java classes:      $($classes.Count)"
Write-Host "  compared entries:  $($resolvedEntries.Count)"
Write-Host "  implemented:       $($statusCounts["implemented"])"
Write-Host "  partial:           $($statusCounts["partial"])"
Write-Host "  missing:           $($statusCounts["missing"])"
