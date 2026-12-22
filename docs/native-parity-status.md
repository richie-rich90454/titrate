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
--exact` with `TITRATE_STDLIB_SHARD=<i>/4`, a per-shard
`TITRATE_NATIVE_FAILURE_LOG`, and `TRC_BINARY_PATH` pointing at a frozen
`.local/trc_frozen.exe` so no concurrent rebuild could contaminate a shard.

**652/680 passed, 28 failed (95.9%).** The headline is unchanged from the
previous measurement, but the failure set churned: 5 files from the earlier
inventory now pass (`datastruct/test_patricia_trie`, `io/test_linecache`,
`itertools/test_itertoolsseq`, `lang/test_assay_ext`, `statistics/test_kde`)
and 5 previously passing files now fail (`util/test_treemap`,
`calculus/test_series`, `calculus/test_calculus`, `util/test_stdlib_aggregators`,
`functools/test_functools`). No link failures occurred: `gdi32` is in
`WINDOWS_STDLIB_DEPS`.

| Shard | Passed | Failed | Total |
|---|---|---|---|
| 0/4 | 160 | 3 | 163 |
| 1/4 | 147 | 4 | 151 |
| 2/4 | 158 | 9 | 167 |
| 3/4 | 187 | 12 | 199 |
| **Total** | **652** | **28** | **680** |

Each shard was run against the frozen binary. Shard 3's first start aborted
with `failed to remove target/debug/trc.exe` (a transient file lock, no test
ran); it was restarted after the lock cleared and the numbers above are from
the restarted run.

### Failure classes

- **12 native miscompiles** (wrong output; all pass on the bytecode VM).
- **5 hard crashes** (3 access violations: `cpython/test_cpython_asyncio`,
  `cpython/test_cpython_round6`, `util/test_stdlib_aggregators`; 2 stack
  overflows: `calculus/test_series`, `calculus/test_calculus`).
- **8 codegen/compile errors** (`trc --native` fails before running).
- **1 compiler panic** (`numeric.rs` shift overflow, `lang/test_vast`).
- **1 runtime-native failure** (thread registry natives,
  `concurrent/test_thread`).
- **1 native/VM semantic divergence** (`is` against an interface,
  `conformance/conformance_interfaces`; the VM's class-only check is the
  documented behaviour, native is "more correct").

The dominant root cause behind most miscompiles and crashes is closures that
capture **function-typed parameters**: compose/curry helpers, comparators,
recursive numerical-derivative closures. See the repros below.

### Full failure inventory

| File | Class | Symptom |
|---|---|---|
| `algorithms/test_algorithms` | miscompile | `shuffle` size: `ArrayList.clone()` native intrinsic returns a 1-element list |
| `calculus/test_series` | crash (stack overflow) | `numericalNthDerivative` closure recursion never terminates |
| `calculus/test_calculus` | crash (stack overflow) | all printed tests PASS, then overflow |
| `concurrent/test_stop_token` | miscompile | registered callback never fires (fn-field in `ArrayList<fn(): void>`) |
| `concurrent/test_thread` | runtime-native | `currentThread` name/id wrong; thread-registry natives |
| `conformance/conformance_async` | codegen-error | `unsupported expression: Await(...)` |
| `conformance/conformance_generics_edge` | codegen-error | `E2003: cannot assign T to int` |
| `conformance/conformance_interfaces` | semantic divergence | `is` against an interface is true natively, false on the VM |
| `conformance/conformance_patterns` | codegen-error | `E2003: cannot assign void to string` |
| `conformance/conformance_regions` | codegen-error | LLVM verify: terminator in the middle of a block, `%tco.body` |
| `cpython/test_cpython_asyncio` | crash (access violation) | crashes right after the header (was a hang) |
| `cpython/test_cpython_fnmeta` | miscompile | `wraps copies name/doc`: `HashMap` keyed by function `Variant` |
| `cpython/test_cpython_partial_closers` | miscompile | `itertools.tee independent iterators` |
| `cpython/test_cpython_round6` | crash (access violation) | json number kinds / dumps roundtrip FAIL, then crash after `cmp_to_key` |
| `cpython/test_cpython_total_ordering` | miscompile | `lt/le/gt` through a fn-field comparator |
| `dataframe/test_dataframe` | miscompile | filter, group aggregate, join |
| `dataframe/test_series` | miscompile | missing/map/filter/sort (null element lost) |
| `datastruct/test_avl_tree` | miscompile | balancing/overwrite/string keys; fn-field comparator |
| `datastruct/test_interval_tree` | miscompile | query/overlap, remove, replace id |
| `functools/test_functools` | miscompile | `Functools.curry returned 10, expected 15` |
| `lang/test_vast` | compiler panic | `numeric.rs:274` shift-left overflow |
| `mail/test_email` | codegen-error | field `boundary` not found on `MimeBase` through `MimeMultipart`; `indexOfChar` ABI |
| `mail/test_mailbox` | codegen-error | `toString__tint` ABI: `i32` vs `double` in `StringBuilder_appendDouble` |
| `net/test_cgitb` | codegen-error | `toString__tint` ABI (same) |
| `net/test_wsgiref` | codegen-error | `toString__tint` ABI (same) |
| `util/test_java_parity_helpers` | miscompile | `String.equals true`, `String.valueOf int/bool` |
| `util/test_stdlib_aggregators` | crash (access violation) | `FAIL: lazy supplier runs once`, then crash in `FunctionExt` |
| `util/test_treemap` | miscompile | `TreeMap live views`: view closures return 0/false |

### Minimal repros for the miscompiles

All pass on the VM and fail natively. Run the harness with `--compat` for
corpus parity (`trc <file> [--native] --compat`).

1. **Closures capturing a function-typed parameter** - the dominant root cause
   (calculus `Series`, `FunctionExt`, `Functools.curry`, comparators,
   `round6`'s `cmp_to_key`). Recursive use overflows the stack or faults;
   calling the same closure twice returns a stale value:
   ```
   fn c(n: int): int {
       if (n <= 0) { return 0; }
       let g: fn(int): int = fn(t: int): int { return c(n - 1); };
       let x: int = g(0);
       let y: int = g(1);
       return 1 + x + y;
   }
   // VM: c(3)=7   native: 5

   fn d(f: fn(double): double, n: int): double {
       if (n <= 0) { return f(1.0); }
       let g: fn(double): double = fn(t: double): double { return d(f, n - 1) + t; };
       return g(1.0) - g(2.0);
   }
   // VM: d(x -> x*x, 2) = -1   native: access violation (0xC0000005)
   ```
   `calculus/test_series` overflows the stack (`0xC00000FD`) in
   `lib/tt/calculus/Series.tr::numericalNthDerivative` because the captured
   `n` never reaches 0. A standalone `FunctionExt.run_all_functionext_tests()`
   crashes at the first test (`composeFn`).
2. **`is` on a `Variant` is always false natively**:
   ```
   public fn probe(v: Variant): void { io::println("is int: " + (v is int)); }
   probe(42); // VM: true   native: false
   ```
   Breaks `String.equals`/`valueOf`, `Json` value-kind checks and `HashMap`
   keyed by `Variant`.
3. **`Variant` holding a bool stringifies as `1`/`0`**, not `true`/`false`:
   inside `probe(true)`, `"" + v` prints `1` natively and `true` on the VM.
   Direct `bool` concatenation is correct, so this is specific to the boxed
   `Variant` path.
4. **`Variant` cast arithmetic (needs `--compat`)**:
   ```
   let m: HashMap<string, Variant> = new HashMap<string, Variant>();
   m.put("n", 7);
   io::println("" + ((m.get("n") as int) + 1));
   // VM: 8   native: 71
   ```
5. `ArrayList.clone()` still dispatches to a native intrinsic that returns a
   1-element list (`algorithms/test_algorithms`, repro unchanged):
   ```
   let src: ArrayList<int> = new ArrayList<int>();
   src.add(1); src.add(2); src.add(3);
   io::println("clone=" + src.clone().size()); // VM: 3  native: 1
   ```
6. Stack overflow without an obvious recursion site (`calculus/test_calculus`,
   after the last PASS) and an access violation in a view-closure cluster
   (`util/test_stdlib_aggregators`, `util/test_treemap`). A minimal
   `KeySetView`-shaped repro (generic class, five fn fields, `implements`)
   passes in isolation, so the view failures may be memory corruption
   carried in from earlier tests in the same binary; not yet isolated.

Historical progression (from `HANDOFF.md` §6): 207/598 at the pre-G1 baseline,
then 437 → 492 → 526 → 548 → 561 → 579 → 581 → 587 → 598 → 601 → 607 → 608 →
610 (on 2026-12-19), then 304/680 on 2026-12-22 before the container/Variant
fixes, and **652/680** after them the same day. A later re-measurement the same
day, after fn-field capture, module-global scoping, container dispatch and
unary `!` fixes, held at **652/680** with a different failure set (5 recovered,
5 regressed). G1 (2026-11-28) reduced native hard crashes from 65 to 0; five
fatal crashes are back in this run.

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
- [ ] **Container values across fields and reassignment** -- **Status: Open
  (recovered in this run, no test yet).** `datastruct/test_patricia_trie` now
  passes. Two distinct miscompiles were previously reproduced: a container
  fetched from a field-held HashMap is a detached copy, and reassigning a
  container local aliases an element already stored elsewhere. Keep open until
  a regression test covers both.
- [ ] **`.clone()` / native intrinsic** -- **Status: Open.** `ArrayList.clone()`
  resolves to a native intrinsic returning a 1-element list rather than the
  `lib/tt` body. Repro 3 above.
- [ ] **`null` inside `ArrayList<Variant>`** -- **Status: Open.** Stored null
  reads back as `0`; breaks `Series`/`DataFrame` missing-value logic. Repro 4
  above.
- [ ] **fn-field (function-valued fields)** -- **Status: Open.** Calls through
  a function-valued field still fail on some receivers: `Task.coro` faults the
  event loop, `TotalOrdering`/`AvlTree` comparators return wrong results, and
  the `StopToken` callback never fires. Confirmed as the wider **closures
  capturing a function-typed parameter** bug (repro 1): `FunctionExt`,
  `Functools.curry`, `Series.numericalNthDerivative` and `round6`'s
  `cmp_to_key` all fail the same way.
- [ ] **`is` on a `Variant` is always false natively** -- **Status: Open.**
  Repro 2. Breaks `String.equals`/`valueOf`, `Json` kind checks and
  `HashMap` keyed by `Variant`.
- [ ] **`Variant` bool stringifies as `1`/`0`** -- **Status: Open.** Repro 3;
  direct `bool` concatenation is correct, so the bug is in the boxed path.
- [ ] **`Variant` cast arithmetic** -- **Status: Open.** Repro 4:
  `(v as int) + 1` yields `71` natively for `v = 7`, `8` on the VM.
- [x] **Linecache crash** -- **Status: Recovered.** `io/test_linecache`
  passes in this run.
- [ ] **Thread registry natives** -- **Status: Open.** `currentThread().getName()`
  and the id returned inside a task are wrong.
- [ ] **`is` against an interface** -- **Status: Open.** Native returns true,
  the VM's documented class-only check returns false
  (`conformance_interfaces`).
- [ ] **Cast failures** -- **Status: Miscompile seen.** `Variant` cast
  arithmetic is wrong natively (repro 4); no `return type cast failed`
  signatures this run.
- [ ] **Stack overflows** -- **Status: Regression.** `calculus/test_series`
  and `calculus/test_calculus` exit `0xC00000FD`; the first is reproduced by
  closure captures (repro 1).
- [ ] **Hard crashes** -- **Status: Regression.** 3 access violations
  (`test_cpython_asyncio`, `test_cpython_round6`, `test_stdlib_aggregators`)
  and 2 stack overflows; the G1 zero-crash state is not restored.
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
- [x] **`unary '!' requires an integer operand, got "{ i64, ptr }"`** --
  **Status: Fixed-compile, still failing.** `test_java_parity_helpers` now
  compiles, but `String.equals`/`String.valueOf` FAIL at runtime (repro 2/3).
- [ ] **View-closure cluster** -- **Status: Open (not isolated).**
  `util/test_treemap` (live views) and `util/test_stdlib_aggregators` (crash in
  `FunctionExt`) fail, while a minimal generic five-fn-field view passes in
  isolation. Possible memory corruption carried between tests.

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
