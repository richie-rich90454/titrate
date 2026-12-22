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

Re-run on **2026-12-22** (Windows, pwsh) against the current corpus of
**680 `.tr` files**, four shards run one at a time,
`cargo test -p trc --test stdlib_runtest --jobs 1 stdlib_runtest_native --
--exact` with `TITRATE_STDLIB_SHARD=<i>/4` and a per-shard
`TITRATE_NATIVE_FAILURE_LOG`.

**652/680 passed, 28 failed (95.9%).** Up from 304/680 measured earlier the same
day, after the gdi32 link fix, the `{i32,ptr}` string-path gate, HashMap
missing-key sentinels, stale container copies, null string locals, and one
stdlib fix in this run (`Asyncio.shield` had an unused, uninferable type
parameter). No link failures occurred: `gdi32` is now in
`WINDOWS_STDLIB_DEPS`.

| Shard | Passed | Failed | Total |
|---|---|---|---|
| 0/4 | 156 | 7 | 163 |
| 1/4 | 148 | 3 | 151 |
| 2/4 | 160 | 7 | 167 |
| 3/4 | 188 | 11 | 199 |
| **Total** | **652** | **28** | **680** |

Shard 2's first attempt was invalid: a concurrent `cargo build` replaced
`target/debug/trc.exe` mid-run and every compile failed with
`native compile: spawn: file not found`. The re-run used `TRC_BINARY_PATH` to a
frozen copy. Do the same whenever a shard may overlap a rebuild.

### Failure classes

- **16 native miscompiles** (wrong output, crash or hang; all pass on the
  bytecode VM): container/value-model codegen bugs. See the repros below.
- **11 codegen/compile errors** (`trc --native` fails before running).
- **1 fixed-compile, not re-run**: `test_cpython_round6` now compiles after the
  `shield` fix but was not executed end to end.

### Full failure inventory

| File | Class | Symptom |
|---|---|---|
| `algorithms/test_algorithms` | miscompile | `shuffle` size: `ArrayList.clone()` native intrinsic returns a 1-element list |
| `conformance/conformance_async` | codegen-error | `unsupported expression: Await(...)` |
| `conformance/conformance_generics_edge` | codegen-error | `E2003: cannot assign T to int` |
| `conformance/conformance_interfaces` | miscompile | `is` against an interface is true natively, false on the VM |
| `conformance/conformance_patterns` | codegen-error | `E2003: cannot assign void to string` |
| `conformance/conformance_regions` | codegen-error | LLVM verify: terminator in the middle of a block, `%tco.body` |
| `cpython/test_cpython_asyncio` | stdlib fixed / hang | `shield` fixed; still hangs in `EventLoop.runForever` (fn-field `Task.coro`) |
| `cpython/test_cpython_fnmeta` | miscompile | `wraps copies name/doc`: `HashMap` keyed by function `Variant` |
| `cpython/test_cpython_partial_closers` | miscompile | `itertools.tee independent iterators` |
| `cpython/test_cpython_round6` | fixed-compile | `shield` compile error gone; not re-run |
| `cpython/test_cpython_total_ordering` | miscompile | `lt/le/gt/ge/eq/ne` through a fn-field comparator |
| `concurrent/test_stop_token` | miscompile | registered callback never fires (fn-field in `ArrayList<fn(): void>`) |
| `concurrent/test_thread` | runtime | `currentThread` name/id wrong; thread-registry natives |
| `dataframe/test_dataframe` | miscompile | filter, group aggregate, join, concat, csv roundtrip, describe |
| `dataframe/test_series` | miscompile | null element lost: `missingCount=0`, `count=3` natively |
| `datastruct/test_avl_tree` | miscompile | balancing/overwrite/string keys; fn-field comparator |
| `datastruct/test_interval_tree` | miscompile | query/overlap, remove, replace id |
| `datastruct/test_patricia_trie` | miscompile | prefix keys, remove; detached copy from a field-held HashMap |
| `io/test_linecache` | miscompile | access-violation crash inside a global `HashMap<string, ArrayList<string>>` |
| `itertools/test_itertoolsseq` | miscompile | `groupby` groups all size 1: container reassignment aliases stored elements |
| `lang/test_assay_ext` | miscompile | access violation mid-suite |
| `lang/test_vast` | codegen-error | compiler panic `numeric.rs:274` shift-left overflow |
| `mail/test_email` | codegen-error | field `boundary` not found on `MimeBase` through `MimeMultipart` |
| `mail/test_mailbox` | codegen-error | `toString__tint` ABI: `i32` vs `double` in `StringBuilder_appendDouble` |
| `net/test_cgitb` | codegen-error | `toString__tint` ABI (same) |
| `net/test_wsgiref` | codegen-error | `toString__tint` ABI (same) |
| `statistics/test_kde` | miscompile | access violation after the last PASS |
| `util/test_java_parity_helpers` | codegen-error | `unary '!' requires an integer operand, got "{ i64, ptr }"` |

### Minimal repros for the miscompiles

All pass on the VM and fail natively.

1. Container reassignment aliases an element already stored in another
   container (`itertools/test_itertoolsseq`, `groupby`):
   ```
   public fn main(): void {
       let out: ArrayList<ArrayList<int>> = new ArrayList<ArrayList<int>>();
       let cur: ArrayList<int> = new ArrayList<int>();
       cur.add(1); cur.add(2);
       out.add(cur);
       cur = new ArrayList<int>();
       cur.add(3);
       out.add(cur);
       io::println("o0=" + out.get(0).size() + " o1=" + out.get(1).size());
       // VM: o0=2 o1=1   native: o0=1 o1=1
   }
   ```
2. A HashMap held in a class field returns a detached copy from `get`, so
   mutating the result is lost (`datastruct/test_patricia_trie`):
   ```
   public class Holder {
       public HashMap<int, ArrayList<int>> m;
       public fn init() { this.m = new HashMap<int, ArrayList<int>>(); }
   }
   public fn main(): void {
       let h: Holder = new Holder();
       h.m.put(1, new ArrayList<int>());
       let g: ArrayList<int> = h.m.get(1);
       g.add(5);
       io::println("stored=" + h.m.get(1).size()); // VM: 1  native: 0
   }
   ```
   A local `HashMap` does not reproduce; the field receiver is required.
3. `ArrayList.clone()` dispatches to a native intrinsic that returns a
   1-element list (`algorithms/test_algorithms`); adding prints to
   `lib/tt/util/ArrayList.tr::clone` changes nothing, so the lib body never
   runs natively:
   ```
   let src: ArrayList<int> = new ArrayList<int>();
   src.add(1); src.add(2); src.add(3);
   io::println("clone=" + src.clone().size()); // VM: 3  native: 1
   ```
4. A `null` stored in `ArrayList<Variant>` comes back as `0`
   (`dataframe/test_series`, `dataframe/test_dataframe`):
   ```
   let v: ArrayList<Variant> = new ArrayList<Variant>();
   v.add(null);
   io::println("null? " + (v.get(0) == null)); // VM: true  native: false
   ```
5. Function-valued fields: `Task.coro` in `lib/tt/concurrent/Asyncio.tr` is
   `fn(): Variant`; `EventLoop.runForever` hangs natively after
   `createTask` (`cpython/test_cpython_asyncio`). The same fn-field dispatch
   breaks `TotalOrdering`'s comparator and `AvlTree`'s comparator.

Historical progression (from `HANDOFF.md` §6): 207/598 at the pre-G1 baseline,
then 437 → 492 → 526 → 548 → 561 → 579 → 581 → 587 → 598 → 601 → 607 → 608 →
610 (on 2026-12-19), then 304/680 on 2026-12-22 before the container/Variant
fixes, and **652/680** after them the same day. G1 (2026-11-28) reduced native
hard crashes from 65 to 0; three access-violation crashes are back in this run.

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
  failures in the 2026-12-22 run.
- [x] **gdi32 missing from the native link line** -- **Status: Fixed.**
  `WINDOWS_STDLIB_DEPS` (`trc/src/codegen/llvm/linker.rs`) now lists `gdi32`;
  the `LNK2019 __imp_StretchDIBits` blocker is gone (no `TITRATE_LINK_LIBS`
  needed).
- [x] **String-like comparison accepts any `{int, ptr}` struct** --
  **Status: Fixed.** The `left string-like struct length field must be i64`
  error did not recur. The fix gates the string path correctly for the
  `Variant`/enum `{ i32, ptr }` layout.
- [ ] **HashMap missing-key sentinels** -- **Status: Open (partial).**
  `HashMap<int, int>.get(missing)` still returns `-2147483648` natively where
  the VM returns `null`; `HashMap<int, string>` returns `null` correctly.
- [ ] **Container values across fields and reassignment** -- **Status: Open.**
  Two distinct miscompiles: a container fetched from a field-held HashMap is a
  detached copy, and reassigning a container local aliases an element already
  stored elsewhere. Repro 1 and 2 above.
- [ ] **`.clone()` / native intrinsic** -- **Status: Open.** `ArrayList.clone()`
  resolves to a native intrinsic returning a 1-element list rather than the
  `lib/tt` body. Repro 3 above.
- [ ] **`null` inside `ArrayList<Variant>`** -- **Status: Open.** Stored null
  reads back as `0`; breaks `Series`/`DataFrame` missing-value logic. Repro 4
  above.
- [ ] **fn-field (function-valued fields)** -- **Status: Open.** Calls through
  a function-valued field still fail on some receivers: `Task.coro` hangs the
  event loop, `TotalOrdering`/`AvlTree` comparators return wrong results, and
  the `StopToken` callback never fires.
- [ ] **Linecache crash** -- **Status: Open.** Access violation in
  `_cache.put`/`get` on a global `HashMap<string, ArrayList<string>>`; the
  crash site moves between runs, which indicates memory corruption.
- [ ] **Thread registry natives** -- **Status: Open.** `currentThread().getName()`
  and the id returned inside a task are wrong.
- [ ] **`is` against an interface** -- **Status: Open.** Native returns true,
  the VM's documented class-only check returns false
  (`conformance_interfaces`).
- [ ] **Cast failures** -- **Status: Not seen this run.** No `return type cast
  failed` / `cannot convert value of type` signatures in the 2026-12-22 logs.
  Keep open until a run confirms.
- [ ] **Stack overflows** -- **Status: Not seen this run.**
- [ ] **Hard crashes** -- **Status: Regression.** `test_assay_ext`,
  `test_kde` and `test_linecache` exit with an access violation
  (`0xC0000005`) after printing their PASS lines; the G1 zero-crash state is
  not restored.
- [ ] **`toString__tint` call ABI** -- **Status: Open.** `bad call 'direct' to
  'toString__tint': arg 0 expected "i32", got "double"` in
  `StringBuilder_appendDouble` (`test_mailbox`, `test_cgitb`,
  `test_wsgiref`).
- [ ] **LLVM module verification: terminator in the middle of a block** --
  **Status: Open.** `%tco.body`, `conformance_regions.tr`.
- [ ] **Compiler panic in `numeric.rs:274`** -- **Status: Open.**
  "attempt to shift left with overflow", `lang/test_vast.tr`.
- [ ] **Unsupported `Await` expression on the native backend** --
  **Status: Open.** `conformance_async.tr`.
- [ ] **`E2003` type mismatches on conformance files** -- **Status: Open.**
  `conformance_patterns` (void to string), `conformance_generics_edge`
  (T to int).
- [ ] **Field dispatch through a subclass** -- **Status: Open.**
  `field 'boundary' not found in class 'MimeBase'` via `MimeMultipart`
  (`mail/test_email`).
- [ ] **`unary '!' requires an integer operand, got "{ i64, ptr }"`** --
  **Status: Open.** `util/test_java_parity_helpers`.

## Mapping to the classifier

| Script category | Audit item(s) |
|---|---|
| LNK1120 linker | Iterator_default LNK1120 (fixed), `.clone()` / LNK (open) |
| unsupported call target | fn-field (open); related unresolved call sites |
| unsupported expression | `Await` (open); `codegen: unsupported expression` signatures |
| unsupported assignment target | `codegen: unsupported assignment target` signatures |
| cast failures | Cast failures (not seen this run) |
| crashes (exit codes) | Hard crashes (regression), stack overflows |
| FAIL lines | wrong-output miscompiles, Variant/container bugs |
| other | vtable stub cascades, synthetic-main failures, `toString__tint` ABI |

A category dropping to zero confirms the signature is gone from that log; it
does not prove a fix unless a regression test accompanies it. When an item is
fixed, add a named regression test and flip its checkbox here in the same
change.
