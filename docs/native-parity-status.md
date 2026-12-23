# Native stdlib parity status

This is the machine-readable tracker for native (LLVM) versus bytecode-VM parity
on the stdlib corpus. It records the harness, the environment gates, the CI
jobs, the latest known result, and a qualitative root-cause checklist.
`scripts/classify-native-failures.ps1` counts failures in a `.local/*.log`
harness log and emits a Markdown table with counts and percentages. Counts are
deliberately not hardcoded here beyond the recorded run below: regenerate them
from a fresh log.

Do not claim parity from this document alone. Re-run the harness.

## Corpus and harness

- Corpus: every `.tr` file under `tests/stdlib/src/tests/` (recursive),
  currently **680 files** (counted 2026-12-22). The harness root is
  `TESTS_DIR` in `trc/tests/stdlib_runtest.rs`.
- Harness: `stdlib_runtest_native` in `trc/tests/stdlib_runtest.rs`. For each
  file it injects a synthetic `main` that calls the file's
  `run_all_*_tests()` aggregators (or its public parameterless `test_*`
  functions), then compiles and runs the file on the native backend and checks
  for `FAIL:` lines or a missing PASS marker.
- Per-file timeout: 30 seconds (`PER_FILE_TIMEOUT_SECS`); a hang is recorded as
  a failure.

## Environment gates

A plain `cargo test` skips the native leg. `stdlib_runtest_native` runs only
when one of these is set:

| Variable | Meaning |
|---|---|
| `TITRATE_STDLIB_SHARD` | `index/count` to run one shard, or `skip` to disable. CI uses this. |
| `TITRATE_NATIVE_PARITY` | Any value (CI nightly uses `1`) runs the full corpus. |
| `TITRATE_STDLIB_WORKERS` | Parallel files; default is available parallelism capped at 8. |
| `TITRATE_NATIVE_FAILURE_LOG` | Path for the failure summary log. |
| `STDLIB_NATIVE_DUMP` | Path for the full per-file native stdout dump. |
| `STDLIB_RUNTEST_ONE` | Runs a single file through `stdlib_runtest_one`. |
| `TRC_BINARY_PATH` | Path to a frozen `trc` binary. Use it when a shard runs while `target/debug/trc.exe` may be rebuilt by another process. |

It also needs the `trc` binary and the `titrate_native` library (the debug
profile for the parity job) built first; `native_capability::native_ready`
skips locally when they or the LLVM dev files are missing, and panics in CI.

## CI jobs

- `.github/workflows/ci.yml`, job `native-parity`: Windows and Ubuntu, 4 shards
  each (`TITRATE_STDLIB_SHARD=<shard>/4`), with `TITRATE_NATIVE_FAILURE_LOG` and
  `STDLIB_NATIVE_DUMP` set. It builds `trc` and `titrate_native` (debug), runs
  `cargo test -p trc --test stdlib_runtest stdlib_runtest_native -- --exact`,
  and uploads the failure log and dump. This is a gating check.
- `.github/workflows/ci.yml`, job `stdlib-corpus`: Windows and Ubuntu, 6 shards,
  runs the VM-only `stdlib_runtest_all`.
- `.github/workflows/nightly-native-stdlib.yml`: daily at 03:17 UTC on Ubuntu
  with `TITRATE_NATIVE_PARITY=1`; uploads `native-stdlib-parity.log`.

## Latest known result

Re-run on **2026-12-23** (Windows, pwsh) against the current corpus of
**680 `.tr` files**, four shards run one at a time,
`cargo test -p trc --test stdlib_runtest --jobs 1 stdlib_runtest_native --
--exact` with `TITRATE_STDLIB_SHARD=<i>/4`, a per-shard
`TITRATE_NATIVE_FAILURE_LOG`, and `TRC_BINARY_PATH` pointing at a frozen
`.local/trc_frozen.exe` built from the tree at the start of the run. The
compiler binary was frozen, but the harness still reads `lib/tt` and the test
files from disk for every file, so concurrent edits to those could affect
individual results. (The working tree did change in `trc/src/codegen/llvm/`
during the run; the frozen binary is what compiled every file, so those edits
did not affect the measurements.)

**673/680 passed, 7 failed (99.0%).** Compared with the previous 670 run,
7 files recovered and 4 newly fail. No link failures and no harness timeouts
occurred.

| Shard | Passed | Failed | Total |
|---|---|---|---|
| 0/4 | 161 | 2 | 163 |
| 1/4 | 148 | 3 | 151 |
| 2/4 | 167 | 0 | 167 |
| 3/4 | 197 | 2 | 199 |
| **Total** | **673** | **7** | **680** |

### Failure classes

- **1 hard crash** (`cpython/test_cpython_partial_closers`): the native binary
  exits with an access violation (`0xC0000005`, exit `-1073741819`) after four
  passing `itertools` lines. This file previously failed with FAIL lines only.
- **2 codegen errors** (`lang/test_result_ext`, `argparse/test_argument_parser`):
  boxing a non-`{ i64, ptr }` value into a `Variant` (`bad call 'direct' to
  'of__Variant_a1': arg 0 expected "{ i64, ptr }", got "{ i32, ptr }"` in
  `transposeResult`; `cannot coerce call arg of type 'i1' to '{ i64, ptr }'` in
  `OptionParser_parseArgs`).
- **4 wrong-output miscompiles** (`lang/test_copy_ext`,
  `cpython/test_cpython_fnmeta`, `util/test_java_parity_helpers`,
  `cpython/test_cpython_total_ordering`).

The dominant remaining root causes are: (a) the `Variant` box ABI only accepts
`{ i64, ptr }`, so an `i32`/`i1` payload is rejected at codegen; (b) container
deep-copy of nested elements (`deepCopy`); (c) method dispatch through a
`Variant` cast to a generic receiver emits typed defaults (`ArrayList.equals`,
`HashMap.replaceAll`); (d) function-valued field dispatch (`total_ordering`);
(e) the crash in partial-closer/`itertools` code.

### Recovered since the previous record (7)

`net_audit/test_audit_regressions` and `xml/test_xmlschema` (both harness
timeouts), `math/test_tensor_ops` (hang), `algorithms/test_algorithms`,
`util/test_slice`, `concurrent/test_thread`, `conformance/conformance_async`.

### Full failure inventory

| File | Class | Symptom |
|---|---|---|
| `lang/test_copy_ext` | miscompile | `FAIL: deepCopy arraylist inner content` |
| `lang/test_result_ext` | codegen-error | `bad call 'direct' to 'of__Variant_a1': arg 0 expected "{ i64, ptr }", got "{ i32, ptr }" (in transposeResult)` |
| `argparse/test_argument_parser` | codegen-error | `cannot coerce call arg of type 'i1' to '{ i64, ptr }' in function OptionParser_parseArgs` |
| `cpython/test_cpython_fnmeta` | miscompile | `FAIL: fnmeta registered info is found`; `wraps returns non-null`; `wraps copies name` |
| `util/test_java_parity_helpers` | miscompile | `FAIL: String.valueOf bool`; `ArrayList.equals true`; `HashMap.replaceAll` |
| `cpython/test_cpython_partial_closers` | crash | access violation after `itertools` accumulate/permutations/repeat/cycle PASS lines |
| `cpython/test_cpython_total_ordering` | miscompile | `FAIL: total_ordering lt/le/gt` |

### Minimal repros for the remaining failures

All pass on the VM and fail natively unless noted. Run the harness with
`--compat` for corpus parity (`trc <file> [--native] --compat`).

1. **Boxed-int `Variant` argument ABI** (`test_result_ext`): a call to
   `of__Variant_a1` passes `{ i32, ptr }` where the callee declares
   `{ i64, ptr }`. Same shape as the `i1` coercion in `OptionParser_parseArgs`:
   the box constructor only accepts a 64-bit first word.
2. **`deepCopy` of nested containers** (`test_copy_ext`): the outer copy is
   correct but the inner `ArrayList` content is not.
3. **Dispatch through a `Variant` cast to a generic receiver emits typed
   defaults** (`ArrayList.equals`, `HashMap.replaceAll`):
   ```
   import tt::util::HashMap;
   class HashMapProbe extends HashMap<string, int> {}
   public fn main(): void {
       let m: HashMap<string, int> = new HashMapProbe();
       m.put("a", 11); m.put("c", 2);
       m.replaceAll(fn(k: string, v: int): int => v * 2);
       io::println("a=" + Integer.toString(m.get("a")));  // VM: 22  native: 11
   }
   ```
   Native warns `method 'replaceAll' cannot be dispatched on 'HashMap'
   receiver; emitting typed default`. `ArrayList.equals(b)` is false even when
   `b` is the same object, after `other as ArrayList<T>`.
4. **Function-valued field dispatch** (`TotalOrdering` comparators; repro from
   the previous record still applies).
5. **`itertools` partial-closer crash**: not yet isolated to a single call;
   the last passing line is `itertools.cycle endless`.

Historical progression (from `HANDOFF.md` §6): 207/598 at the pre-G1 baseline,
then 437 → 492 → 526 → 548 → 561 → 579 → 581 → 587 → 598 → 601 → 607 → 608 →
610 (on 2026-12-19), then 304/680 on 2026-12-22 before the container/Variant
fixes, **652/680** after them, **667/680** on 2026-12-23 after the closure
capture, Variant shape/identity, interface-`is`, analyzer typing, `vast` shift,
mid-block terminator, thread ident and asyncio fixes, **670/680** on
2026-12-23 after the float-switch, inherited field access, char coercion,
round6 Variant and closure `toString`/identity fixes, and **673/680** on
2026-12-23 after the long-truncation, `Pty` overload, `HashMap` desync,
iterator-aliasing, import-scoping, PRNG-range, tensor-hang, descending-iterator
and algorithm-overload fixes. G1 (2026-11-28) reduced native hard crashes from
65 to 0; this run has one hard crash again.

## Refresh the counts

```powershell
pwsh scripts/classify-native-failures.ps1 .local/native_dump_run.log
```

With no argument the script picks the newest `native*.log` under `.local/`.
Redirect stdout to a `.md` file to archive a snapshot. The harness writes a
full dump when `STDLIB_NATIVE_DUMP` is set. Note the script parses the
`STDLIB_NATIVE_DUMP` format (`[<path>.tr]` headers), not the
`TITRATE_NATIVE_FAILURE_LOG` inventory format (`=== [n/total] <path> [class] ===`).

## Root-cause checklist

Status key: **Fixed** = the root cause was removed by the audit fix; **Open**
= still a known gap. Fixed items stay in the tracker so a regression is
visible when the same signature reappears in a fresh log. Statuses record the
root-cause audit at the time of writing and must be re-verified by a fresh run.

- [x] **Iterator_default LNK1120 (linker)** -- **Status: Fixed.** No link
  failures in the 2026-12-23 run.
- [x] **gdi32 missing from the native link line** -- **Status: Fixed.**
  `WINDOWS_STDLIB_DEPS` (`trc/src/codegen/llvm/linker.rs`) lists `gdi32`.
- [x] **String-like comparison accepts any `{int, ptr}` struct** --
  **Status: Fixed.** The `left string-like struct length field must be i64`
  error did not recur.
- [ ] **HashMap missing-key sentinels** -- **Status: Open (partial).**
  `replaceAll` through a generic receiver still fails in
  `test_java_parity_helpers`.
- [x] **Container write with a mutating argument** -- **Status: Fixed.**
- [ ] **Container values across fields and reassignment** -- **Status: Open
  (no regression test yet).**
- [ ] **`.clone()` / native intrinsic** -- **Status: Recovered this run**
  (`test_algorithms` passes); no regression test yet.
- [ ] **`null` inside `ArrayList<Variant>`** -- **Status: Open, not isolated
  this run.**
- [ ] **fn-field (function-valued fields)** -- **Status: Open.**
  `TotalOrdering` still fails.
- [x] **`is` on a `Variant` is false for `string`/`bool`** -- **Status:
  Fixed.** `String.equals` passes, but `String.valueOf bool` still FAILs
  (`test_java_parity_helpers`).
- [ ] **`is` on a `Variant` does not see subclasses** -- **Status: Open.**
- [ ] **`Variant` bool stringifies as `1`/`0`** -- **Status: Open.** Matches the
  `String.valueOf bool` failure.
- [ ] **`Variant` == null matches boxed `0`** -- **Status: Recovered this run**
  (`test_slice` passes); not re-verified directly.
- [ ] **`Variant` cast arithmetic** -- **Status: Open, not re-verified.**
- [x] **Module-qualified static call resolves to a same-named function from
  another module** -- **Status: Fixed.** The `Math.min` repro compiles and
  `test_tensor_ops` passes.
- [ ] **Dispatch through a `Variant` cast to a generic receiver** --
  **Status: Open.** Typed defaults are still emitted for `ArrayList.equals` and
  `HashMap.replaceAll`.
- [ ] **Overload tie-break `remove(int)` vs `remove(T)`** -- **Status: Open,
  not re-verified.** `test_slice` and `descendingIterator` now pass.
- [x] **`LinkedList.descendingIterator` returns an exhausted iterator** --
  **Status: Recovered.**
- [x] **Linecache crash** -- **Status: Recovered.**
- [x] **Thread registry natives** -- **Status: Recovered.** `test_thread`
  passes.
- [x] **`is` against an interface** -- **Status: Fixed.**
- [ ] **Cast failures** -- **Status: Not seen this run.**
- [x] **Stack overflows** -- **Status: Fixed.**
- [ ] **Hard crashes** -- **Status: Regressed.** `test_cpython_partial_closers`
  now exits with an access violation.
- [x] **`toString__tint` call ABI** -- **Status: Fixed.**
- [x] **LLVM module verification: terminator in the middle of a block** --
  **Status: Fixed.**
- [x] **Compiler panic in `numeric.rs:274`** -- **Status: Fixed.**
- [x] **Unsupported `Await` expression on the native backend** -- **Status:
  Recovered.** `conformance_async` passes.
- [x] **Float scrutinee in `switch`** -- **Status: Fixed.**
- [x] **`E2003` type mismatches on conformance files** -- **Status: Fixed.**
- [x] **Field dispatch through a subclass** -- **Status: Fixed.**
- [ ] **`unary '!' requires an integer operand`** -- **Status: Open
  (compiles, fails at runtime).** `test_java_parity_helpers` still has
  `equals`/`replaceAll` failures.
- [x] **View-closure cluster** -- **Status: Fixed.**
- [ ] **`Variant` box constructor only accepts `{ i64, ptr }`** -- **Status:
  Open (new).** `of__Variant_a1` rejects an `i32` payload and an `i1` payload.
- [ ] **30 s per-file harness timeout** -- **Status: Open (harness).** No
  timeouts occurred in this run.

## Mapping to the classifier

| Script category | Audit item(s) |
|---|---|
| LNK1120 linker | none in this run |
| unsupported call target | fn-field (open) |
| unsupported expression | none in this run |
| unsupported assignment target | none in this run |
| cast failures | Variant cast dispatch (open) |
| crashes (exit codes) | `test_cpython_partial_closers` access violation |
| container type mismatch | `test_result_ext`, `test_argument_parser` |
| FAIL lines | wrong-output miscompiles, Variant/container bugs |
| other | fnmeta/wraps, total_ordering, java-parity helpers |

A category dropping to zero confirms the signature is gone from that log; it
does not prove a fix unless a regression test accompanies it. When an item is
fixed, add a named regression test and flip its checkbox here in the same
change.
