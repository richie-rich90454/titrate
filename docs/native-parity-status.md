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
  functions), then compiles and runs the file on both the bytecode VM and the
  native backend and compares the results.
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
**680 `.tr` files**, four shards, `cargo test -p trc --test stdlib_runtest
--jobs 1 stdlib_runtest_native -- --exact` with `TITRATE_STDLIB_SHARD=<i>/4`.

**304/680 passed, 376 failed.** This is a large regression against the
610/610 recorded on 2026-12-19: the corpus grew and compiler-side blockers
now dominate. It is not a stdlib-logic regression - every wrong-output file
listed below passes on the bytecode VM.

| Shard | Passed | Failed | Total |
|---|---|---|---|
| 0/4 | 73 | 90 | 163 |
| 1/4 | 64 | 87 | 151 |
| 2/4 | 82 | 85 | 167 |
| 3/4 | 85 | 114 | 199 |

Failure breakdown (per-shard `TITRATE_NATIVE_FAILURE_LOG` inventories):

- **358** `Native backend error: codegen: left string-like struct length
  field must be i64, got "i32"` - the dominant blocker (see the checklist).
- **18** others:
  - wrong output (all pass on the VM): `test_lru_map` (eviction order),
    `test_patricia_trie` (put/overwrite, prefix keys, remove),
    `test_stop_token` (register callback did not fire),
    `test_cpython_fnmeta` (wraps copies doc), `test_cuckoo_filter`
    (remove), `test_trie_map` (put/get, longest prefix, remove/empty key),
    `test_avl_tree` (string keys), `test_interval_tree` (replace id),
    `conformance_interfaces` (`is` against interface),
    `test_cpython_total_ordering` (lt/le/gt).
  - compile/link-time compiler failures: `conformance_patterns`
    (`E2003` void to string), `conformance_generics_edge` (`E2003` T to
    int), `conformance_regions` (LLVM verify: terminator in the middle of
    a block, `%tco.body`), `conformance_async` (unsupported `Await`
    expression), `test_mailbox`, `test_cgitb`, `test_wsgiref`
    (`bad call 'direct' to 'toString__tint'`: i32 vs double),
    `test_vast` (compiler panic, `numeric.rs:274` shift-left overflow).

### Environment blocker on this run

Without an extra linker library **every** native program fails to link on
Windows:

```
LNK2019: unresolved external symbol __imp_StretchDIBits
LNK1120: 1 unresolved externals
```

`titrate_native` acquired a Win32 window paint path (`StretchDIBits`) in
`810c7e8b`, but `WINDOWS_STDLIB_DEPS` in
`trc/src/codegen/llvm/linker.rs` does not list `gdi32`. The shard runs above
were made with `TITRATE_LINK_LIBS=gdi32` so the rest of the corpus could be
measured; the gate itself stays red until the linker lists `gdi32`.

Historical progression (from `HANDOFF.md` §6): 207/598 at the pre-G1 baseline,
then 437 → 492 → 526 → 548 → 561 → 579 → 581 → 587 → 598 → 601 → 607 → 608 →
610 (on 2026-12-19), then **304/680** on 2026-12-22. G1 (2026-11-28) reduced
native hard crashes from 65 to 0.

## Refresh the counts

```powershell
pwsh scripts/classify-native-failures.ps1 .local/native_dump_run.log
```

With no argument the script picks the newest `native*.log` under `.local/`.
Redirect stdout to a `.md` file to archive a snapshot. The harness writes a
full dump when `STDLIB_NATIVE_DUMP` is set.

## Root-cause checklist

Status key: **Fixed** = the root cause was removed by the audit fix; **Open**
= still a known gap. Fixed items stay in the tracker so a regression is
visible when the same signature reappears in a fresh log. Statuses record the
root-cause audit at the time of writing and must be re-verified by a fresh run.

- [x] **Iterator_default LNK1120 (linker)** -- **Status: Fixed.** A generic
  default method body emitted no symbol for implementers of the iterator
  interface, producing an unresolved external at link time. The headless
  emission fix removed it. Watch for `LNK1120`/`LNK2019` in fresh logs.
- [ ] **`.clone()` / LNK** -- **Status: Open.** Cloning a generic container can
  still leave an unresolved native symbol at link time. Tracked separately
  from Iterator_default because the call site and fix are different.
- [ ] **Cast failures** -- **Status: Open.** `return type cast failed` and
  `cannot convert value of type 'X' to 'ptr'` at native call sites remain.
- [x] **Variant private fields** -- **Status: Fixed.** Private field access
  through a `Variant` no longer produces a codegen failure.
- [x] **StructExt** -- **Status: Fixed.** The struct-extension packing and
  unpacking path no longer produces the recorded native failure.
- [ ] **fn-field (function-valued fields)** -- **Status: Open.** Calls through
  a function-valued field still fail to extract or bitcast the function
  pointer on some receivers. Still reproduced on 2026-12-22 by
  `concurrent/test_stop_token.tr` (a callback stored in
  `ArrayList<fn(): void>` never fires natively; it fires on the VM).
- [x] **Crashes / nonzero exit codes** -- **Status: Fixed (G1).** Native hard
  crashes fell from 65 to 0 across the G1 fix waves: skeleton-class null
  vtables, LLVM select/PHI assertions, stale container slots (infinite loops),
  accumulated loop allocas (stack overflows), use-after-delete/domtree misuse,
  the 37-file Variant `readLine` vtable cascade, qualified class resolution,
  container/Variant coercion, function-value native marshalling,
  cross-function throw and try/catch IR terminators, generic self-call arity,
  overload/constructor binding, missing native bridges, i32/ptr coercion, and
  NaN/null-sentinel semantics. The remaining `FAIL:` lines are functional
  output mismatches, not crashes.
- [x] **Audio ABI** -- **Status: Fixed.** The audio native ABI mismatch behind
  the recorded failures was corrected.
- [ ] **Stack overflows** -- **Status: Open.** Recursion and mangling
  collisions can still overflow the native stack.
- [ ] **gdi32 missing from the native link line** -- **Status: Open.** Since
  `810c7e8b` the native runtime references `StretchDIBits`, but
  `WINDOWS_STDLIB_DEPS` (`trc/src/codegen/llvm/linker.rs`) lacks `gdi32`, so
  every native link fails with `LNK2019 __imp_StretchDIBits`. Adding
  `TITRATE_LINK_LIBS=gdi32` works around it. Minimal repro: compile any
  `main` with `trc --native` on Windows.
- [ ] **String-like comparison accepts any `{int, ptr}` struct** --
  **Status: Open.** `is_string_struct`
  (`trc/src/codegen/llvm/calls_static.rs:375`) only checks "two fields, int
  then ptr", so `Variant`/enum values laid out as `{ i32, ptr }` enter the
  string-equality path, which then demands an i64 length
  (`trc/src/codegen/llvm/binary_cmp.rs:15-31`, call site line 347).
  Minimal repro (fails natively, passes on the VM):
  ```
  import tt::util::HashMap;
  public fn f(m: HashMap): ArrayList { return m.keys(); }
  public fn main(): void { io::println("PASS"); }
  ```
  This accounts for 358 of the 376 failures. The fix belongs in the LLVM
  backend: gate the string path on `{ i64, ptr }` (or the Titrate type
  being `string`).
- [ ] **Native generic `HashMap` missing-key defaults** -- **Status: Open.**
  `HashMap<int, int>.get(missing)` returns `-2147483648` natively (VM:
  `null`), and `HashMap<string, long>.get(missing) == null` is `false`
  natively (VM: `true`). Explains the native-only FAILs in `LruMap`,
  `PatriciaTrie`, `TrieMap`, `AvlTree`, `IntervalTree`.
- [ ] **`toString__tint` call ABI** -- **Status: Open.** `codegen: bad call
  'direct' to 'toString__tint': arg 0 expected "i32", got "double" (in
  StringBuilder_appendDouble)` in `test_mailbox`, `test_cgitb`,
  `test_wsgiref`.
- [ ] **LLVM module verification: terminator in the middle of a block** --
  **Status: Open.** `%tco.body` block, `conformance_regions.tr`.
- [ ] **Compiler panic in `numeric.rs:274`** -- **Status: Open.**
  "attempt to shift left with overflow", `lang/test_vast.tr`.
- [ ] **Unsupported `Await` expression on the native backend** --
  **Status: Open.** `conformance_async.tr`.

## Mapping to the classifier

| Script category | Audit item(s) |
|---|---|
| LNK1120 linker | Iterator_default LNK1120 (fixed), `.clone()` / LNK (open) |
| unsupported call target | fn-field (open); related unresolved call sites |
| unsupported expression | `codegen: unsupported expression` signatures |
| unsupported assignment target | `codegen: unsupported assignment target` signatures |
| cast failures | Cast failures (open) |
| crashes (exit codes) | Crashes (fixed), stack overflows (open) |
| FAIL lines | Audio ABI (fixed) and other wrong-output cases |
| other | Vtable and synthetic-main failures not covered above |

A category dropping to zero confirms the signature is gone from that log; it
does not prove a fix unless a regression test accompanies it. When an item is
fixed, add a named regression test and flip its checkbox here in the same
change.
