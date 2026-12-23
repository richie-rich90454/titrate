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
`.local/trc_frozen.exe` built from the tree at the start of the run (including
the uncommitted codegen fixes) so no concurrent rebuild could contaminate a
shard. The compiler binary was frozen, but the harness still reads `lib/tt` and
the test files from disk for every file, so concurrent edits to those could
affect individual results.

**670/680 passed, 10 failed (98.5%).** Compared with the previous 667 run,
7 files recovered and 4 newly fail. Three of the 4 new failures are
timeout-sensitive: two pass when re-run in isolation and one is a real hang.
No link failures occurred: `gdi32` is in `WINDOWS_STDLIB_DEPS`.

| Shard | Passed | Failed | Total |
|---|---|---|---|
| 0/4 | 162 | 1 | 163 |
| 1/4 | 149 | 2 | 151 |
| 2/4 | 165 | 2 | 167 |
| 3/4 | 194 | 5 | 199 |
| **Total** | **670** | **10** | **680** |

### Failure classes

- **2 harness timeouts that pass in isolation** (`net_audit/test_audit_regressions`
  native compile timeout; `xml/test_xmlschema` native run timeout). Re-built
  with the harness's synthetic main, they compile in 18.5 s and 17.5 s and run
  in 2.2 s and 0.1 s. The 30 s per-file timeout is too tight for large
  synthetic mains; this is environmental, not a miscompile.
- **1 real hang** (`math/test_tensor_ops`): the isolated run is still stuck
  after 180 s, right after `tensorProduct`, inside `tensorTrace`. Root cause is
  the `Math.min` misdispatch below (the loop bound becomes garbage).
- **5 wrong-output miscompiles** (`algorithms/test_algorithms`,
  `util/test_slice`, `util/test_java_parity_helpers`,
  `cpython/test_cpython_total_ordering`, `cpython/test_cpython_partial_closers`).
- **1 runtime-native failure** (thread registry natives,
  `concurrent/test_thread`).
- **1 codegen error** (`conformance/conformance_async`, `Await` unsupported).

The dominant remaining root causes are: (a) module-qualified static calls that
fall back to bare-name resolution and bind a same-named function from another
module (`Math.min`); (b) method dispatch through a `Variant` cast to a generic
receiver emits typed defaults (`ArrayList.equals`, `HashMap.replaceAll`);
(c) `is`/`==` soundness on boxed `Variant`s (`0 as Variant == null` is true,
subclass `is` is false); (d) function-valued field dispatch
(`total_ordering`, `itertools.tee`).

### Recovered since the previous record (7)

`conformance/conformance_patterns` (float switch), `cpython/test_cpython_fnmeta`,
`cpython/test_cpython_round6`, `dataframe/test_series`,
`datastruct/test_avl_tree`, `datastruct/test_interval_tree`, `mail/test_email`.

### Full failure inventory

| File | Class | Symptom |
|---|---|---|
| `net_audit/test_audit_regressions` | harness timeout (env) | native compile timeout after 30 s; isolated compile 18.5 s, run 2.2 s, all PASS |
| `xml/test_xmlschema` | harness timeout (env) | native run timeout after 30 s; isolated run 0.1 s, all PASS |
| `math/test_tensor_ops` | hang | stuck >180 s in `tensorTrace`; `n = Math.min(rows, cols)` is misdispatched (below) |
| `algorithms/test_algorithms` | miscompile | `FAIL: shuffle basic size`; inside the corpus file `arr.clone()` yields size 0 where a standalone clone yields 5 |
| `util/test_slice` | miscompile | `Slice.slice ArrayList negative step` size 4 vs 3; `stop = 0` is treated as absent because `0 as Variant == null` is true natively |
| `util/test_java_parity_helpers` | miscompile | `LinkedList.descendingIterator`; `Iterator.remove` x2; `ArrayList.equals true`; `HashMap.replaceAll`; `HashMap.equals true` |
| `cpython/test_cpython_total_ordering` | miscompile | `lt/le/gt/ge/eq/ne` through a fn-field comparator |
| `cpython/test_cpython_partial_closers` | miscompile | `itertools.tee independent iterators` |
| `concurrent/test_thread` | runtime-native | `currentThread inside task` name mismatch; `Thread.getName` empty |
| `conformance/conformance_async` | codegen-error | `unsupported expression: Await(...)` |

### Minimal repros for the remaining failures

All pass on the VM and fail natively unless noted. Run the harness with
`--compat` for corpus parity (`trc <file> [--native] --compat`).

1. **Module-qualified static call binds a same-named function from another
   module** -- root cause of the `test_tensor_ops` hang:
   ```
   import tt::math::Math;
   import tt::lang::Double;
   public fn main(): void {
       let n = Math.min(2.0, 2.0);        // VM: 2.0
       io::println(Double.toString(n));
   }
   // trc --native: codegen: cannot convert value of type 'ptr' to 'double' in function main
   ```
   `calls_static.rs` falls back to bare-name resolution (`resolve_user_fn`,
   around `trc/src/codegen/llvm/calls_static.rs:337`) instead of resolving
   `Math.min` in module `Math`; several stdlib modules declare a 2-arg `min`.
2. **`0 as Variant == null` is true natively** (breaks negative-step slicing):
   ```
   fn probe(v: Variant): void { io::println("v==null: " + (v == null)); }
   public fn main(): void { probe(0); probe(null); }
   // VM: false, true      native: true, true
   ```
   The Variant null test at `trc/src/codegen/llvm/calls_member.rs:3044`
   (`variant_slot_is_null`) treats a boxed `0` as null because both words are
   zero.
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
4. **Overload tie-break differs from the VM for `remove(int)` vs
   `remove(T = int)`**:
   ```
   let list: ArrayList<int> = new ArrayList<int>();  // [1, 2, 3]
   let it: ArrayListIterator<int> = new ArrayListIterator<int>(list);
   it.next(); it.remove();
   // VM: size 2, get(0)=2     native: size 3, get(0)=1 (no-op)
   ```
   `ArrayListIterator.remove` (`lib/tt/util/ArrayListIterator.tr:26`) calls the
   ambiguous `this.list.remove(this.lastIndex)`.
5. **`LinkedList.descendingIterator()` yields an exhausted iterator**:
   ```
   let l: LinkedList<int> = new LinkedList<int>(); l.addLast(3); l.addLast(4); l.addLast(5);
   let it: Iterator<int> = l.descendingIterator();
   while (it.hasNext()) { ... }        // VM: 543   native: "" (hasNext false immediately)
   ```
6. **Context-sensitive `clone()` / monomorphization**: inside
   `tests/stdlib/src/tests/algorithms/test_algorithms.tr`, `shuffle<int>` ->
   `arr.clone()` returns size 0; the same clone in a small file returns 5.
7. **`Await` is unsupported on the native backend** (`conformance_async.tr`).
8. **Function-valued field dispatch**: `TotalOrdering` comparators and
   `itertools.tee` (repros in the previous record still apply).
9. **Thread registry natives**: `currentThread()` inside a task and
   `Thread.getName()` do not see the started thread.

Historical progression (from `HANDOFF.md` §6): 207/598 at the pre-G1 baseline,
then 437 → 492 → 526 → 548 → 561 → 579 → 581 → 587 → 598 → 601 → 607 → 608 →
610 (on 2026-12-19), then 304/680 on 2026-12-22 before the container/Variant
fixes, **652/680** after them, **667/680** on 2026-12-23 after the closure
capture, Variant shape/identity, interface-`is`, analyzer typing, `vast` shift,
mid-block terminator, thread ident and asyncio fixes, and **670/680** on
2026-12-23 after the float-switch, inherited field access, char coercion,
round6 Variant and closure `toString`/identity fixes. G1 (2026-11-28) reduced
native hard crashes from 65 to 0; this run has no hard crashes.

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
  `AvlTree` now passes, but the underlying `HashMap<int, int>.get(missing)`
  sentinel was not re-verified this run.
- [x] **Container write with a mutating argument** -- **Status: Fixed.**
  `datastruct/test_avl_tree` and `datastruct/test_interval_tree` pass in this
  run.
- [ ] **Container values across fields and reassignment** -- **Status: Open
  (no regression test yet).**
- [ ] **`.clone()` / native intrinsic** -- **Status: Open.** Standalone
  `ArrayList<int>.clone()` now returns the full list, but inside
  `test_algorithms.tr` it returns an empty list (repro 6), so the
  monomorphization/dispatch bug is context-sensitive.
- [ ] **`null` inside `ArrayList<Variant>`** -- **Status: Open, not isolated
  this run.**
- [ ] **fn-field (function-valued fields)** -- **Status: Open (partial).**
  `TotalOrdering` and `itertools.tee` still fail; `StopToken` and `TreeMap`
  live views pass.
- [x] **`is` on a `Variant` is false for `string`/`bool`** -- **Status:
  Fixed.** `String.equals` and `String.valueOf bool` now PASS.
- [ ] **`is` on a `Variant` does not see subclasses** -- **Status: Open.**
  `v is Base` is false for a `Sub` instance (also false on the VM), but native
  and VM disagree for a `Probe extends ArrayList` boxed through an
  `ArrayList`-typed variable (`is ArrayListProbe`: VM true, native false).
- [ ] **`Variant` bool stringifies as `1`/`0`** -- **Status: Open.** A
  `(v is X)` boolean concatenated into a string still prints `1`/`0` natively.
- [ ] **`Variant` == null matches boxed `0`** -- **Status: Open.** New this
  run; repro 2, breaks `test_slice` negative-step.
- [ ] **`Variant` cast arithmetic** -- **Status: Open, not re-verified.**
- [ ] **Module-qualified static call resolves to a same-named function from
  another module** -- **Status: Open.** `Math.min` returns `ptr` natively
  (repro 1); the `test_tensor_ops` hang follows from it.
- [ ] **Dispatch through a `Variant` cast to a generic receiver** --
  **Status: Open.** Typed defaults are emitted for `ArrayList.equals` and
  `HashMap.replaceAll` (repro 3).
- [ ] **Overload tie-break `remove(int)` vs `remove(T)`** -- **Status: Open.**
  Native picks the element overload where the VM picks the index overload
  (repro 4).
- [ ] **`LinkedList.descendingIterator` returns an exhausted iterator** --
  **Status: Open.** Repro 5.
- [x] **Linecache crash** -- **Status: Recovered.**
- [ ] **Thread registry natives** -- **Status: Still Open.**
- [x] **`is` against an interface** -- **Status: Fixed.**
- [ ] **Cast failures** -- **Status: Not seen this run.**
- [x] **Stack overflows** -- **Status: Fixed.**
- [x] **Hard crashes** -- **Status: Fixed in this run.** `cpython_round6`
  now passes; no access violations were recorded.
- [x] **`toString__tint` call ABI** -- **Status: Fixed.**
- [x] **LLVM module verification: terminator in the middle of a block** --
  **Status: Fixed.**
- [x] **Compiler panic in `numeric.rs:274`** -- **Status: Fixed.**
- [ ] **Unsupported `Await` expression on the native backend** --
  **Status: Open.** `conformance_async.tr`.
- [x] **Float scrutinee in `switch`** -- **Status: Fixed.**
  `conformance_patterns` passes; the former `flow.rs:627` panic is gone.
- [x] **`E2003` type mismatches on conformance files** -- **Status: Fixed.**
- [x] **Field dispatch through a subclass** -- **Status: Fixed.**
  `mail/test_email` passes.
- [ ] **`unary '!' requires an integer operand`** -- **Status: Open
  (compiles, fails at runtime).** `test_java_parity_helpers` still has
  `equals`/`replaceAll` failures.
- [x] **View-closure cluster** -- **Status: Fixed.**
- [ ] **30 s per-file harness timeout** -- **Status: Open (harness).** Two
  files exceed it only in the shard run and pass in isolation; consider
  raising `PER_FILE_TIMEOUT_SECS` or making it configurable.

## Mapping to the classifier

| Script category | Audit item(s) |
|---|---|
| LNK1120 linker | none in this run |
| unsupported call target | fn-field (open); static-call bare-name fallback |
| unsupported expression | `Await` (open) |
| unsupported assignment target | none in this run |
| cast failures | Variant cast dispatch (open) |
| crashes (exit codes) | none; one real hang |
| FAIL lines | wrong-output miscompiles, Variant/container bugs |
| other | vtable/typed-default cascades, thread registry, harness timeouts |

A category dropping to zero confirms the signature is gone from that log; it
does not prove a fix unless a regression test accompanies it. When an item is
fixed, add a named regression test and flip its checkbox here in the same
change.
