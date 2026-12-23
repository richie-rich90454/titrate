# VM stdlib corpus status

Triage of the bytecode-VM stdlib corpus run, recorded 2026-12-23 on Windows
(pwsh), branch `main`, while other agents were editing the tree. Re-run before
trusting the counts:

```powershell
cargo test -p trc --test stdlib_runtest --jobs 1 stdlib_runtest_all -- --exact
```

Fresh result: **668/680 passed, 12 failed (9 compile/run errors, 3 files with
FAIL lines)**. The per-file timeout is 180 s (`PER_FILE_TIMEOUT_SECS` in
`trc/tests/stdlib_runtest.rs`), the VM step limit defaults to 10,000,000
(`DEFAULT_MAX_STEPS`, `trc/src/bytecode/vm/mod.rs:218`, overridable with
`TITRATE_MAX_STEPS`).

Classes: **VM** = genuine VM/compiler bug, **AMBIG** = ambiguous-overload
resolution, **TEST** = test/library bug (the VM is not at fault).

## Inventory

| # | File | Class | Symptom |
|---|---|---|---|
| 1 | `algorithms/test_algorithms.tr` | AMBIG | `ambiguous call to 'reverse': matches tt.algorithms.Algorithms, tt.lang.Integer` |
| 2 | `binary/test_xdrlib.tr` | AMBIG | `ambiguous call to 'toString': matches tt.lang.Double, tt.lang.Integer` |
| 3 | `os/test_fcntl.tr` | VM | `bytecode verification failed in function #697 'tt.os.Pty.spawn' at ip 59: local index 2 ... (local_count 2)` |
| 4 | `os/test_fork.tr` | VM | same verifier error, function #659 |
| 5 | `os/test_pty.tr` | VM | same verifier error, function #659 |
| 6 | `time/test_business_calendar.tr` | VM | `VM step limit of 10000000 exceeded` (still exceeds at 100,000,000) |
| 7 | `time/test_date_range.tr` | VM | `VM step limit of 10000000 exceeded` (still exceeds at 100,000,000) |
| 8 | `util/test_graph.tr` | AMBIG | `ambiguous call to 'toString': matches tt.lang.Integer, tt.lang.String` |
| 9 | `util/test_graph_util.tr` | AMBIG | `ambiguous call to 'toString': matches tt.lang.Double, tt.lang.Integer` |
| 10 | `random/test_prng.tr` | TEST | `FAIL: Xoshiro256 nextDouble out of [0,1)` |
| 11 | `time/test_chrono.tr` | VM | `FAIL: 1000ms should equal 1s`, `FAIL: timeSinceEpoch wrong`, `FAIL: compareTo early < late` |
| 12 | `time/test_cron.tr` | VM | `FAIL: CronExpression.nextExecution returned empty` (x2), `nextNExecutions size=0`, `Cron.next ... empty` |

There are **0 environment-specific failures** in this run. The two step-limit
files were re-run single-file with `TITRATE_MAX_STEPS=100000000` and still hit
the limit, so they are infinite loops, not a tight default.

---

## A. Same-name, same-arity module functions are compiled twice (3 files)

**Files:** `os/test_fcntl.tr`, `os/test_fork.tr`, `os/test_pty.tr`.

`tt.os.Pty` declares two top-level functions with the same name and arity:

- `lib/tt/os/Pty.tr:104` `public fn spawn(argv: ArrayList<string>): int`
- `lib/tt/os/Pty.tr:118` `public fn spawn(command: string): int`

During registration, module functions are keyed only by the mangled name, so
the second declaration overwrites the first in `function_map`
(`trc/src/bytecode/compiler/resolver.rs:528`). During body compilation,
`compile_module_program` collects *every* `FunctionDef` with the same mangled
name and arity and compiles *each declaration's body into each index*
(`trc/src/bytecode/compiler/resolver.rs:746-777`). The chunk is never cleared
between compilations, so both bodies are concatenated in one function while
`local_count` reflects only the last one; the verifier then rejects local
references from the earlier body. Class methods already have a
`Vec<u16>`-per-name overload table; module functions do not.

**Minimal repro** (fails at load, before any call):

```titrate
import tt::os::Pty;

public fn main(): void {
    io::println("pty import ok");
}
```

`trc --compat pty_import.tr` ->
`Runtime error: bytecode verification failed in function #659 'tt.os.Pty.spawn' at ip 59: local index 2 at ip 59 is out of range (local_count 2)`

**Related finding:** same-arity overloads in the main file do not collide in
the function table, but call dispatch still picks the wrong overload by bare
name:

```titrate
import tt::lang::Integer;
import tt::util::ArrayList;
public fn describe(x: string): string { return "string:" + x; }
public fn describe(xs: ArrayList<string>): string { return "list:" + Integer.toString(xs.size()); }
public fn main(): void {
    let xs: ArrayList<string> = new ArrayList<string>(); xs.add("a");
    io::println(describe("hi"));   // string:hi
    io::println(describe(xs));     // string:ArrayList__string(...)  -- wrong overload
}
```

**Next action:** key module functions by name + arity + parameter types (as
class methods are), and compile exactly one declaration per slot; make call
dispatch score same-arity overloads. Do not edit `lib/tt/os/Pty.tr` to work
around it.

---

## B. Long (64-bit) values are truncated by I32 opcodes (4 files)

**Files:** `time/test_date_range.tr`, `time/test_business_calendar.tr`,
`time/test_chrono.tr`, `time/test_cron.tr`.

The VM has no static width on values: a `long` that fits in 32 bits is held as
`Value::Int`, and the I32 opcodes truncate any 64-bit operand back to `i32`
(`trc/src/bytecode/vm/step_stack_arith.rs:95` for `ADD_I32`,
`:278`/`:293` for `MUL_I32`/`MUL_I64`'s `(Int, Int)` arm). The compiler also
emits I32 opcodes for `long + int` when one side's type is unknown:
`wider_type` maps `(Unknown, I32)` to `I32`
(`trc/src/bytecode/compiler/inference.rs:145`), and a field access infers as
`Unknown` (`inference.rs:69`).

**Minimal repro** (truncation):

```titrate
import tt::lang::Long;
class Box { public long v; public fn init(v: long) { this.v = v; } }
public fn main(): void {
    let b: Box = new Box(1704067200000);
    io::println(Long.toString(b.v + 86400000));  // -948416512, expected 1704153600000
    let y: long = b.v;
    io::println(Long.toString(y + 86400000));    // 1704153600000 (correct)
}
```

**Minimal repro** (`MUL_I64` with two `Int`-tagged longs):

```titrate
import tt::time::Chrono;
import tt::lang::Long;
public fn main(): void {
    let a: ChronoDuration = new ChronoDuration(1000, Chrono.milli());
    let p: Period = a.period;
    let np: Period = Chrono.nano();
    io::println(Long.toString(a.ticks * p.num * np.den)); // -727379968, expected 1000000000000
}
```

**Consequences:**

- `DateTime.plusDays` (`lib/tt/time/DateTime.tr:420-422`,
  `new DateTime(this.epochMillis + n * 86400000)`) truncates:
  `DateTime.fromISO("2024-01-01").plusDays(1)` = `1969-12-21`.
  `DateRange.dateRangeIntStep` (`lib/tt/time/DateRange.tr:13`) and
  `BusinessCalendar` (`lib/tt/time/BusinessCalendar.tr:63-68`) then loop
  forever because `current` moves backwards and never reaches `endDt`.
- `CronExpression.nextExecution` (`lib/tt/time/Cron.tr:36-57`) computes
  `limit = dt.plusDays(1461)`, which becomes a 1970 date; the loop condition
  `candidate.isBefore(limit)` is immediately false, so it returns `""`.
- `ChronoDuration.countAs` (`lib/tt/time/Chrono.tr:103-110`) computes
  `ticks * num * den` with `MUL_I64` on two `Int` values, so `toNanos()` is
  wrong; `equals`, `compareTo` and `TimePoint.timeSinceEpoch` inherit it.

**Next action:** make the I32/I64 arithmetic opcodes widen when either operand
is `Long` (never truncate), or make `wider_type` return `I64` for
`(Unknown, I32)` and infer member-access types from field declarations. The
`MUL_I64` `(Int, Int)` arm should produce a `Long`.

---

## C. Ambiguous-overload resolution (4 files)

The documented rules are in `docs/guide/modules.md:52-88`: exact parameter
match wins, then a unique arity match, otherwise an error naming every
candidate. Two gaps remain.

### C1. Imported candidates are not scoped per module (3 files)

**Files:** `binary/test_xdrlib.tr`, `util/test_graph.tr`,
`util/test_graph_util.tr`.

`imported_function_candidates`
(`trc/src/bytecode/compiler/resolver.rs:475-502`) scans one compiler-wide
`symbol_table`; `register_imported_function_candidate` keys entries as
`name#definingModule` (`resolver.rs:445-469`). A bare call in module M
therefore sees `toString`/`reverse` imported by *any* module in the program,
not just by M.

The paired evidence is decisive: `lib/tt/util/Graph.tr:243` calls bare
`toString(from)` and imports no `toString` at all, yet

- `util/test_graph.tr` (imports `Integer`, `String`) reports matches
  `tt.lang.Integer, tt.lang.String`;
- `util/test_graph_util.tr` (imports `Integer`, `Double`) reports matches
  `tt.lang.Double, tt.lang.Integer`.

The candidate set changes with the *importer's* imports, not with Graph's.
`lib/tt/util/Pair.tr:11` (`toString(this.first)`, also no import) is the call
site for `test_xdrlib.tr`; `test_xdrlib.tr` imports `Integer` and `Double`,
which is exactly the reported pair.

**Correct resolution:** per `modules.md`, candidates must come from M's own
imports only. In `Graph.tr`/`Pair.tr` that is the empty set, and the call
should fall through to the builtin/value `toString`. In `XdrLib`'s closure
only `Double.toString` is imported by `XdrLib.tr` itself, so a scoped
resolution would pick `tt.lang.Double.toString` there.

**Next action:** scope the `#module` candidates by importing module (key
`name#importingModule#definingModule`, or a per-module scope stack) instead of
one global table.

### C2. Tie-break ignores explicit type arguments (1 file)

**File:** `algorithms/test_algorithms.tr`, call
`reverse<int>(data)` (`tests/stdlib/src/tests/algorithms/test_algorithms.tr:189`
with `data: ArrayList<int>`).

Candidates:

- `tt.algorithms.Algorithms.reverse<T>(arr: ArrayList<T>)` -
  `lib/tt/algorithms/Algorithms.tr:275`
- `tt.lang.Integer.reverse(n: int)` - `lib/tt/lang/Integer.tr:204`

The call is explicit about `<int>`, which only a generic function can accept,
and the argument is an `ArrayList`, not an `int`. But `data` is inferred as
`InferredType::Class` (a class-typed local carries no element type), and
`param_type_matches` returns `None` for `Class`
(`trc/src/bytecode/compiler/expr_call.rs:136-157`), so *both* candidates count
as exact matches and the call errors.

**Correct resolution:** `tt.algorithms.Algorithms.reverse` - the explicit type
argument rules out the non-generic `Integer.reverse`, and `ArrayList<int>` is
not an `int`.

**Next action:** treat explicit call-site type arguments as a constraint
(only generic candidates remain), and/or infer `ArrayList<T>`-typed locals well
enough to reject scalar parameters.

---

## D. Test/library bug (1 file)

**File:** `random/test_prng.tr` - `FAIL: Xoshiro256 nextDouble out of [0,1)`.

`lib/tt/random/Prng.tr:171-174` computes
`(val & 0x7FFF...F) as double / 9223372036854775807.0`. Both the masked value
and the divisor round to `2^63` as `double`, so the quotient is exactly `1.0`
for values near the maximum - correct IEEE-754 round-to-nearest behavior, not
a VM miscompile. The test legitimately rejects `1.0`.

**Minimal repro:**

```titrate
let mask: long = 9223372036854775799;
io::println(Double.toString(mask as double / 9223372036854775807.0)); // 1
```

**Next action:** fix the formula in `Prng.nextDouble` (e.g. use the top 53 bits:
`((val >> 11) & 0x1FFFFFFFFFFFFF) as double / 9007199254740992.0`, or divide by
`9223372036854775808.0`). The native backend passes this test only because its
`long`-to-`double` conversion truncates instead of rounding - that conversion
is the part worth reviewing separately.

---

## Suggested fix order

1. Section A (verifier failures): a table-keying fix unblocks three files and
   any module with same-arity overloads.
2. Section B (long truncation): fixes 4 files and removes the two infinite
   loops; also likely the root of other latent date/time mismatches.
3. Section C1/C2 (resolution): 4 files.
4. Section D: one-line library formula fix.
