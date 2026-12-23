# VM stdlib corpus status

Triage of the bytecode-VM stdlib corpus run, recorded 2026-12-23 on Windows
(pwsh), branch `main`. Re-run before trusting the counts:

```powershell
cargo test -p trc --test stdlib_runtest --jobs 1 stdlib_runtest_all -- --exact
```

Fresh result: **667/680 passed, 13 failed (12 compile/run errors, 1 file with
FAIL lines)**. The per-file timeout is 180 s (`PER_FILE_TIMEOUT_SECS` in
`trc/tests/stdlib_runtest.rs`), the VM step limit defaults to 10,000,000
(`DEFAULT_MAX_STEPS`, `trc/src/bytecode/vm/mod.rs:218`, overridable with
`TITRATE_MAX_STEPS`).

Classes: **VM** = genuine VM/compiler bug, **LIB** = library/test bug (the VM
resolves correctly; the stdlib source is wrong), **AMBIG** = ambiguous-overload
resolution, **TEST** = test bug.

## Inventory

| # | File | Class | Symptom |
|---|---|---|---|
| 1 | `chem/test_integrator.tr` | LIB | `Cannot resolve function 'computeForces' at line 95` |
| 2 | `chem/test_md.tr` | LIB | same |
| 3 | `chem/test_rhf.tr` | LIB | `Cannot resolve function 'identity' at line 72` |
| 4 | `chem/test_rhf_diag.tr` | LIB | same |
| 5 | `chem/test_rhf_integrals.tr` | LIB | same |
| 6 | `chem/test_rhf_matrix.tr` | LIB | same |
| 7 | `math/test_matrix.tr` | LIB | same |
| 8 | `math/test_matrix_decomp.tr` | LIB | same |
| 9 | `math/test_matrix_edge.tr` | LIB | same |
| 10 | `math/test_matrix_ops.tr` | LIB | same |
| 11 | `math/test_matrix_props.tr` | LIB | same |
| 12 | `random/test_continuousdist.tr` | LIB | same |
| 13 | `concurrent/test_stop_token.tr` | VM | `FAIL: StopState register callback did not fire` |

There are **0 environment-specific failures** in this run.

## Recovered since the previous record (12)

The previous run recorded 668/680 with these failures, all now passing:
`algorithms/test_algorithms`, `binary/test_xdrlib`, `os/test_fcntl`,
`os/test_fork`, `os/test_pty`, `time/test_business_calendar`,
`time/test_date_range`, `util/test_graph`, `util/test_graph_util`,
`random/test_prng`, `time/test_chrono`, `time/test_cron`.

The fixes that landed since then (long truncation, `Pty` overload slots,
`HashMap` desync, iterator aliasing, import scoping, PRNG range, switch/float,
inherited fields, char coercion, `Optional` path, tensor hang, descending
iterator, algorithm overloads) removed every one of them.

---

## A. Missing imports now exposed by module-scoped resolution (12 files)

**Files:** the 12 compile errors in the inventory.

Bare calls used to resolve against one compiler-wide candidate table, so a
function imported by *any* module was visible everywhere. Resolution is now
scoped to the calling module, which is correct, and two stdlib files turn out
to be missing imports:

- `lib/tt/math/linalg/MatrixDecomp.tr:72` (`luDecompose`) calls bare
  `identity(n)` but imports only `NDArray`, `Math`, `MathAdvanced`,
  `ArrayList`, `Variant`, `MatrixProps` - not `tt::math::linalg::Matrix`,
  which declares `identity`. Every test that imports `Matrix` fails through
  `Matrix` -> `MatrixDecomp` (10 files).
- `lib/tt/chem/Integrator.tr:95` calls bare `computeForces(ff, mol)` but does
  not import `tt::chem::ForceFieldNonbonded`, which declares it (2 files).

**Next action:** add the two imports. Do not weaken the resolution scoping.

---

## B. StopState register callback (1 file)

**File:** `concurrent/test_stop_token.tr` - `FAIL: StopState register callback
did not fire`. Reproduces deterministically single-file
(`STDLIB_RUNTEST_ONE=concurrent/test_stop_token.tr`), so it is not a timing
flake. The other lines of the file pass, including `StopSource requestStop
fires callbacks`, `fn field closure dispatch` and `loop closure capture`, so
the failure is specific to the callback registered through `StopState`.

**Next action:** inspect the `StopState.register` path and the token it hands
out; compare with `StopSource.requestStop`.

---

## Suggested fix order

1. Section A: two import lines, 12 files.
2. Section B: one VM/StopState investigation.
