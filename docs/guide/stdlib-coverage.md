# Standard library coverage report

`docs/stdlib-coverage.json` is a generated inventory of public declarations in
`lib/tt/**/*.tr`. It is not a hand-maintained checklist.

## What the report is, and what it is not

The report answers one narrow question: which public `fn`, `class`, `interface`,
and `enum` declarations exist in the standard library source today? Every count
is computed from the files found under `lib/tt` at generation time. No counts
are hardcoded in the generator.

The report does **not** answer whether those declarations are correct, tested,
exposed on all three backends, or equivalent to any external API. It is an
inventory, not proof of parity with the reference lists named in
`ROADMAP.md` section 21. In particular, it makes no claim of Java, Python, or
NumPy parity, and a high API count is not a 100% coverage result. Closing the
gap between this inventory and a reference list remains the work described in
`ROADMAP.md` phases 9–13.

## Regenerating

Run from the workspace root with PowerShell 7 (`pwsh`):

```
pwsh scripts/gen-stdlib-coverage.ps1
```

The script writes three reports from the same scan:

- `docs/stdlib-coverage.json` - per-domain inventory of public declarations;
- `docs/numpy-coverage.json` - NumPy top-level reference coverage;
- `docs/reference/cpython-coverage.json` - CPython module reference coverage
  (see below).

It reads only `lib/tt/**/*.tr`; it does not run the compiler or any tests.
Output is deterministic: given the same source tree, repeated runs produce
byte-identical JSON (files are sorted with an ordinal comparison, and no
timestamp is recorded).

If a new top-level directory is added under `lib/tt`, the script stops with an
error naming that directory. Add it to the domain mapping in the generator
before regenerating; an unmapped directory is never silently dropped.

## Statuses

| Status | Meaning in this report |
|---|---|
| `implemented` | A public `fn`, `class`, `interface`, or `enum` declaration with that name exists in the listed `.tr` file at the listed line. |

That is the only status emitted today. It is a source-presence marker, not a
quality gate. It does not imply:

- a `.tr` test exists for the API;
- a generated doc page exists for it;
- a cross-backend parity test passes;
- a capability tag or benchmark has been added;
- behavior matches a CPython, Java SE, NumPy, or any other reference API.

`partial`, `missing`, and `explicitly-excluded` appear in `ROADMAP.md` section
21 as the reference-list audit vocabulary. They are not produced by this
generator, which only scans declarations. The Phase 15 generator described
below emits them for the Java/C++/Python collection reference lists; adding
them elsewhere still means performing a real comparison, not relabeling the
present inventory.

## Fields

Each API entry carries `name`, `kind`, `module`, `source`, `line`, `status`, and
`referenceList`. The `referenceList` value is the label for the API's domain
from the `ROADMAP.md` section 21 table; it identifies which reference set the
domain is ultimately meant to be compared against. Its presence does not mean
that comparison has been done.

Each domain carries `moduleCount` (number of `.tr` files mapped to it) and
`apiCount` (number of public declarations found in them). Top-level `totals`
repeats the sums.

## Current inventory

Consult `docs/stdlib-coverage.json` for the current per-domain module and API
totals. This guide deliberately does not hardcode a snapshot: the counts change
whenever `.tr` files are added, removed, or edited, and a hand-maintained table
would go stale. Regenerate the JSON with `pwsh scripts/gen-stdlib-coverage.ps1`
rather than editing it by hand. These numbers describe source size only, not
test coverage or reference-list parity.

## Phase 15 collection coverage (G11)

The reference lists for Phase 15 live in `docs/collections-jvm.json`,
`docs/collections-cpp.json`, and `docs/collections-python.json`. Their
per-entry source-vs-reference inventory is `docs/collection-coverage.json`:
each Java, C++, and Python entry is mapped to a concrete Titrate class file,
with a status of `implemented`, `partial`, `missing`, or
`explicitly-excluded` and a reason for aliases. This is distinct from the
general API inventory above: it compares named reference entries against
`lib/tt` rather than counting every public declaration.

The inventory is generated, never hand-edited, by:

```
pwsh scripts/gen-collection-coverage.ps1
```

It reports source presence only. An `implemented` entry is not evidence of a
passing self-test, bytecode-VM execution, or cross-backend parity.

## Java SE API coverage (java.util / java.lang / java.io / java.nio.file)

`docs/java-coverage.json` is a curated, per-API comparison of the Java-facing
surface of `lib/tt` against Java SE. It complements the class-level JVM
inventory in `docs/collection-coverage.json`: that report asks whether a Java
collection type has a Titrate counterpart at all, while this one asks which
methods of that type are actually covered.

The dataset is generated, never hand-edited, by:

```
pwsh scripts/gen-java-coverage.ps1
```

The generator scans `lib/tt/**/*.tr` for public declarations (plus interface
members, which are public without the keyword), then resolves each entry of the
curated reference table in the script to a `<file-stem>.<declaration>` target.
Only APIs that were actually compared are listed, so the report is a curated
subset, not a full Java SE surface audit.

Statuses use the shared vocabulary above:

| Status | Meaning here |
|---|---|
| `implemented` | A counterpart was located and compared; behavior matches for the compared use. |
| `partial` | A counterpart exists but differs in the way named in `reason` (for example a map `keySet()` returns an `ArrayList` snapshot instead of a live `Set` view). |
| `missing` | No counterpart was located. |

`implemented` does not mean byte-for-byte Java equivalence, test coverage, or
availability on every backend. A target that no longer resolves is downgraded
to `missing` instead of being silently kept.

At the time of writing the curated table covers 14 Java classes and 288 API
entries: 287 `implemented`, 1 `partial`, 0 `missing`. Per-class counts live in
the JSON `summary` and `classes` fields; treat those numbers as a snapshot and
regenerate the file rather than editing it by hand.

Recent closers: `ArrayList.sort(Comparator)` via the generic top-level
`sortWith`, `TreeMap.remove(Object)` via `removeEntry` (returns the removed
value), `String.indexOf(int)` via `indexOfChar`, `String.chars()` via the lazy
`charsIterator`, `Character.codePointAt(char[],int)` via the string overload
`codePointAtString`, and `StringBuilder.charAt`/`capacity` now return a real
UTF-16 code unit and track capacity. Same-arity overloads do not dispatch on
type in this VM, so these are named variants; the reason field records that.
The array-returning `LinkedList.toArray`, `HashSet.toArray`, `File.list`, and
`String.getBytes` are now counted `implemented`: `ArrayList` is the stdlib's
canonical array/sequence type (`E[]` and `byte[]` are not language types), the
same mapping already used for `ArrayList.toArray`. `File.deleteOnExit` is
`implemented` because the VM runs the `Atexit` hook on normal termination
(main return or `Sys.exit`), matching JVM shutdown-hook behavior.

The six entries that used to be `missing` (`ArrayList.remove(Object)`,
`ArrayList.equals(Object)`, `HashMap.computeIfPresent`, `HashMap.compute`,
`HashMap.replaceAll`, `HashMap.equals`) are now reached through the `.tr`
vtable: the VM's native `ArrayList`/`HashMap` dispatcher falls through on an
unknown method, and `remove(Object)` is routed to the native index remove only
for an Int/Long argument. `File.canRead`/`canWrite`/`canExecute`/`isHidden` are
backed by `Fs_access` (mode 2/4/8, `libc::access` on Unix, try-open on Windows)
and `Fs_isHidden` (Windows hidden attribute, dot-file on Unix).

`Optional.hashCode` now uses the universal `valueHash`/`valueEquals` helpers
(equality is the language `==`; the hash is the Java 31-multiplier hash of the
value's string form, 0 when empty), which satisfies the equal-values-equal-hash
contract. `Path.register(service, recursive)` now returns a `WatchKey` from a
minimal `WatchService`/`WatchKey` pair built on the polling `FileWatcher`
(`WatchService.poll()` drains pending events into the key), so the Java API
shape exists even though no OS-native watch kinds are selected.
`BufferedReader.readCodeUnit()` returns one UTF-16 code unit as an int (-1 at
EOF) and `readInto(buffer, count)` aliases the existing `readChars` buffer form.

The remaining `partial` entry is a semantic limit, not missing source:
`BufferedReader.read()` is line-oriented (returns the next line as a string)
and cannot be overloaded by return type, so the Java `read() -> int` shape lives
in `readCodeUnit()` instead.

## NumPy top-level coverage (Phase E)

`docs/numpy-top-level.json` is the reference list of NumPy top-level API names,
each tagged with a category (`creation`, `math`, `reduction`, `linalg`,
`random`, `io`, `dtype`, `sorting`, `indexing`, `manipulation`, `fft`). Its
per-entry inventory is `docs/numpy-coverage.json`, generated by the same
command:

```
pwsh scripts/gen-stdlib-coverage.ps1
```

The generator resolves each entry through a documented alias table to a
`<file-stem>.<declaration>` target under `lib/tt/math` or `lib/tt/ml` (for
example `sqrt` -> `MathAdvanced.sqrt`, `sum` -> `NDArrayReduce.sum`, `inv` ->
`MatrixDecomp.inverse`). The file-stem qualification keeps same-named
declarations distinct, so `Math.sqrt` and `MathAdvanced.sqrt` are not confused.

Statuses in `docs/numpy-coverage.json`:

| Status | Meaning |
|---|---|
| `implemented` | The alias target is a public declaration under `lib/tt/math` or `lib/tt/ml`; `reason` names the alias. |
| `missing` | No alias exists (`reason` is `no Titrate counterpart`), or the alias target has no public declaration in those directories. |
| `partial` | Reserved; not emitted today, because no approximate match is asserted without a real comparison. |

This is a source-presence check, not a behavioral comparison. `missing` means
the named API has no resolved Titrate declaration, not that the surrounding
functionality is absent. `implemented` does not imply NumPy-equivalent
semantics, tests, or backend parity.

## What "reference parity" means

A reference list (NumPy top-level names, CPython module APIs, the Java/C++/
Python collection types) names an external API surface. **Reference parity**
means every entry on that list has been compared, one by one, against a
concrete Titrate declaration and judged on behavior - not just on whether a
similarly named function exists.

The vocabularies used across the coverage reports are:

| Status | Meaning |
|---|---|
| `implemented` | A Titrate declaration was found and its behavior matches the reference for the compared use. |
| `partial` | A declaration was found, but its semantics differ in a way named in `reason` (for example a different return type or a narrower input). |
| `missing` | No Titrate counterpart was located, or the recorded target no longer declares anything. |
| `explicitly-excluded` | Deliberately out of scope, with a reason. |

Parity is per entry, never per module count. A report that lists only resolved
entries is a curated subset, not proof that the rest of the module is covered;
a report with `missing` entries is more honest than one that silently drops
them. The inventory in `docs/stdlib-coverage.json` is not a parity report at
all: it counts declarations without comparing them to anything.

## CPython stdlib reference coverage

`docs/reference/cpython-coverage.json` is a curated dataset for CPython 3.12
modules that already have Titrate counterparts: `math`, `json`, `os`, `sys`,
`datetime`, `string`, `collections`, `itertools`, `functools`, `re`,
`pathlib`, `time`, `random`, `subprocess`, `threading`, and `asyncio`. It is
deliberately a **curated subset** - only APIs that were actually compared are
listed - and it makes no claim of full Python module parity. Each entry records
the CPython API, the resolved Titrate target, the declaring file, and a status
(`implemented`, `partial`, or `missing`) with a reason naming any semantic
difference.

At the time of writing it covers 16 modules and 183 compared APIs: 179
`implemented`, 4 `partial`, 0 `missing`. The counts are a snapshot;
regenerate the file rather than editing it by hand.

Recent closers: `itertools.accumulate` (integer addition default),
`itertools.permutations` (full-length default), `itertools.repeat` and
`itertools.cycle` (endless lazy `Iterator` forms), `itertools.tee`
(independent iterators sharing one buffer), `itertools.groupby` (lazy
`[key, group-iterator]` pairs via `groupbyLazy`), `itertools.chain` and
`itertools.product` (the array-based call form is the language's varargs
equivalent; `productAll` takes the pools plus `repeat`), `functools.reduce`
(CPython argument order via `reduceFunc`), `functools.cmp_to_key`
(`cmpToKey` now returns a key function wrapping values in a `CmpKey`),
`pathlib.Path.iterdir` (lazy iterator), `time.localtime` (`StructTime` with
struct_time fields; `tm_isdst` is 0), `re.match` via `Regex.matchAtStart`
(returns `Match` or null), `re.findall` via `Regex.findAllStrings`,
`os.stat` (`Os.stat` builds a stat_result-shaped map from the `Fs_stat`
native: mode, ino, dev, nlink, uid, gid, size, atime, mtime, ctime as epoch
seconds plus isFile/isDir/isSymlink; on Windows uid/gid/ino/dev are 0, nlink
is 1, mode is the file-type bits plus a readonly-derived permission and
ctime is the creation time),
`subprocess.run` via `Subprocess.runResult` (a `SubprocessResult` with stdout
and the exit code; stderr is empty because no native captures it), the
`subprocess.PIPE`/`DEVNULL` constants, `threading.active_count`,
`threading.Thread.name`/`ident`/`is_alive`/`daemon` (registry-backed get/set:
the name set before `start` is applied at registration, the ident is the OS
identity, liveness clears when the task finishes, and the daemon flag decides
shutdown: the exit hook joins non-daemon threads and detaches daemons, with
`setDaemon` rejected after start),
`json.loads`/`json.dumps` (`Json.loadsNative`/`Json.dumpsNative` convert between
JSON and native values: object <-> `HashMap<string, Variant>`, array <->
`ArrayList<Variant>`, number -> `int` when integral else `double`; the
`JsonValue` tree API stays available), `os.environ` (`EnvironView` is a live
read-through mapping over the process environment), `asyncio.shield`
(returns a wrapper task whose cancellation does not cancel the inner task), and
`functools.wraps` (`FnMeta` keeps a side table keyed by the function value;
`wraps` copies the wrapped function's name/doc/module onto the wrapper and
`wrapperInfo` reads it back. Function values are stable keys on the bytecode VM
- a closure's identity is its code index plus captured cells - while the
tree-walking interpreter treats closures as never-equal. Metadata is supplied
through `registerFnMeta`, since a function value carries no intrinsic
`__name__`/`__doc__`).

`time.process_time` is backed by `Time_processTime` (registered in
`natives/lookup.rs`): `libc::clock() / libc::CLOCKS_PER_SEC` on Unix and
`GetProcessTimes` (kernel + user time) through the `winapi` crate on Windows.

The remaining 4 `partial` entries are representation, platform, or language
limits:

- `string.Formatter` handles positional, numbered and named fields,
  conversions and most specs, but not attribute/index field access or nested
  fields inside a spec.
- `threading.Thread` runs a non-capturing task on its own OS thread in an
  isolated VM (the `Task` model); a capturing closure still runs synchronously
  on the calling thread because its shared cells cannot cross a thread
  boundary.
- `threading.current_thread` returns a `CurrentThread` record carrying the
  same registry handle, ident, name and daemon as the started `Thread`
  (`equals`/`equalsThread` compare exactly those), but not the instance
  itself: the `.tr` object cannot cross into the isolated VM a task runs in.
- `asyncio.to_thread` runs the closure on an isolated OS thread and copies a
  capturing closure's upvalues when they are Send-safe; the returned `Future`
  joins the task on first `get()`, which blocks the cooperative loop, and a
  capture set that is not Send-safe runs synchronously on the loop thread.

`threading.Thread.daemon` is now `implemented`: the registry flag decides what
normal shutdown does. The `Atexit` exit hook joins non-daemon threads and
detaches daemons, so a daemon thread never blocks process exit, and
`setDaemon` raises `RuntimeError` once the thread has started. The hook tracks
the `Thread` objects started from the main VM; a thread started from inside an
isolated task VM is outside its list.

The dataset is generated, never hand-edited, by the same command:

```
pwsh scripts/gen-stdlib-coverage.ps1
```

The generator resolves each target against a `<file-stem>.<declaration>` index
of every public declaration under `lib/tt`. A target that no longer exists is
reported as `missing` rather than silently dropped. To compare another API, add
it to the `$cpythonEntries` table in the generator and rerun; do not add an
entry whose target you have not checked.

## C17/C23 and POSIX reference coverage

`docs/reference/c-coverage.json` is a curated, per-API comparison of the
C-facing surface of `lib/tt` against the C17/C23 standard library headers
(`assert`, `complex`, `ctype`, `errno`, `fenv`, `float`, `inttypes`, `limits`,
`locale`, `math`, `setjmp`, `signal`, `stdalign`, `stdarg`, `stdatomic`,
`stdbit`, `stddef`, `stdint`, `stdio`, `stdlib`, `string`, `time`, `wchar`,
`threads`) plus the POSIX/system facilities the stdlib claims (files and file
descriptors, `mmap`, processes, pipes, signals, sockets, termios, poll/select,
`dlopen`, mutexes and threads, clocks, environment, resource limits).

The dataset is generated, never hand-edited, by:

```
pwsh scripts/gen-c-coverage.ps1
```

The generator scans `lib/tt/**/*.tr` for public declarations (functions,
classes, interfaces, enums, and public consts), then resolves each entry of the
curated reference table to a `<file-stem>.<declaration>` target. Only APIs that
were actually compared are listed, so the report is a curated subset, not a
full C or POSIX surface audit.

Statuses use the shared vocabulary above:

| Status | Meaning here |
|---|---|
| `implemented` | A counterpart was located and compared; behavior matches for the compared use. |
| `partial` | A counterpart exists but differs in the way named in `reason` (for example a C string function mapped to an immutable Titrate string operation, or a full-width type mapped to a `CType` descriptor). |
| `missing` | No counterpart was located. |

At the time of writing the table covers 37 categories and 568 API entries:
354 `implemented`, 112 `partial`, 102 `missing`. Per-category counts live in
the JSON `summary` and `categories` fields; treat them as a snapshot and
regenerate the file rather than editing it by hand.

The ten most recent closers were `math.h` `fdim`, `logb`, `ilogb`, `lround`,
`llround`, and `nan` in `Math`, plus `ctype.h` `iscntrl`, `isgraph`, `ispunct`,
and `isxdigit` in `String` (`isCntrl`, `isGraph`, `isPunct`, `isXdigit`). Each is
covered by the module's `run_all_*_tests` aggregator.

What remains is mostly structural, not a missing module:

- `fenv.h` is entirely `missing`: the VM exposes no rounding-mode or
  floating-point exception-flag control.
- `stdatomic.h` has the atomic classes but no `memory_order` parameter.
- `stdio.h` lacks the `scanf`/`vprintf` families, `FILE` error indicators
  (`feof`, `ferror`, `clearerr`), `setvbuf`, `ungetc`, and descriptor access
  (`fileno`, `fdopen`).
- `string.h` has the string operations but no raw-memory forms (`memcpy`,
  `memmove`, `memset`, `memchr`), and Titrate strings are immutable so the
  pointer-writing functions (`strcpy`, `strncpy`, `strdup`) do not apply.
- POSIX descriptors are not exposed, so `dup`/`dup2` and `fstat` are absent;
  `shutdown`, `sigaction`/`sigprocmask`, `alarm`, `pclose`, `clock_settime`, and
  `dlerror` are also missing.
- `mbstate_t` and the wide/multibyte conversion-state model are approximated by
  stateless UTF-8 helpers in `Character`.

## C++23/STL, Go, Julia and R reference coverage

Four more curated reference reports follow the same pattern as the C/POSIX
one. Each is generated from `lib/tt/**/*.tr` and resolves a hand-curated
reference table against the public declaration index, so an entry is listed
only because it was actually compared. They are not full audits of the
respective ecosystems.

```
pwsh scripts/gen-cpp-coverage.ps1
pwsh scripts/gen-go-coverage.ps1
pwsh scripts/gen-julia-coverage.ps1
pwsh scripts/gen-r-coverage.ps1
```

Output files: `docs/reference/cpp-coverage.json`,
`docs/reference/go-coverage.json`, `docs/reference/julia-coverage.json`,
`docs/reference/r-coverage.json`. All four use the same `implemented` /
`partial` / `missing` vocabulary as the C report, with `partial` always naming
the difference in its `reason`.

| Ecosystem | Source | Categories | Compared | Implemented | Partial | Missing |
|---|---|---|---|---|---|---|
| C++23/STL + Boost | `cpp-coverage.json` | 13 | 154 | 122 | 19 | 13 |
| Go stdlib | `go-coverage.json` | 16 | 113 | 82 | 15 | 16 |
| Julia Base/Stdlib | `julia-coverage.json` | 7 | 82 | 72 | 7 | 3 |
| R base/stats | `r-coverage.json` | 8 | 79 | 49 | 17 | 13 |

Totals across the four datasets: 428 compared API entries, 325
`implemented`, 58 `partial`, 45 `missing`.

### C++23/STL + Boost

Covers containers, iterators/ranges views, algorithms, functional adapters,
`optional`/`variant`/`expected`/`any`, smart pointers, strings/`string_view`/
format, regex, iostream and filesystem, chrono, random, math/complex, bitset/
span, threading/atomics/futures, and selected Boost libraries. Most STL
containers, algorithms and concurrency primitives have counterparts.

What remains is mostly model differences rather than missing modules: there is
no ownership smart pointer (`unique_ptr`, `make_shared`) because objects are
GC-managed (`RefCount`/`WeakRef` are explicit helpers); atomics expose no
`memory_order`; `mem_fn`, `not_fn` and `reference_wrapper` have no counterpart;
and `tuple` is limited to the `Tuple2`..`Tuple4` classes.

### Go standard library

Covers `net/http`, `crypto/tls`, `encoding/*`, `compress`, `sync`, `context`,
`log/slog`, `text/template`, `testing`, `os`, `time`, `math/rand`, `math/bits`,
`strings`/`unicode`, `database/sql`, and Go-tooling entry points.

The largest gaps are `context` (no cancellation-tree context type), template
actions (`text/template` is simple substitution), and the testing extras
(`testing.B` benchmarks, `testing/quick`). `encoding/gob`, `compress/bzip2`,
`compress/lzw`, and X.509 certificate parsing are also absent. HTTP, JSON,
base64/hex, sync primitives, `strings`, `math/rand`, and `os` file/environment
calls are largely covered.

### Julia Base/Stdlib

Covers arrays and broadcasting, linear algebra (`lu`, `qr`, `svd`, `eigen`,
`cholesky`, solves, norms), statistics, distribution objects, random sampling,
dates, strings and parsing, and ODE/solver-adjacent entry points.

Linear algebra, distributions and core statistics are well covered. Remaining
gaps are `eachindex`, the `ODEProblem` solver protocol (solvers take callbacks
instead), a root-finding entry point, and some iterator adapters.

### R base/stats

Covers vectors, data frames, the apply family, distributions, statistical
tests, linear models (`lm`/`glm`), time series (`arima`), and graphics
functions.

Data-frame operations and descriptive statistics are well covered, and
`pacf` maps to `TimeSeries.partialAutocorrelation`. The main gaps are the
graphics layer (`barplot`, `boxplot`, `legend`, `par`), model accessors
(`coefficients`, `residuals`), nonparametric/ANOVA tests (`wilcox.test`,
`aov`), and `vapply`/`mapply`. R's `d/p/q/r` distribution family is represented
as distribution objects, which is why most distribution rows are `partial`.


