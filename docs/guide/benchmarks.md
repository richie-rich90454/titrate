# Benchmarks

Real numbers from the Criterion suite in `trc/benches/`, measured on one
machine. This page records exactly what was measured, what was not, and why.
Every figure below comes from a Criterion `estimates.json` produced by an
actual run - none are copied from elsewhere or estimated.

## Environment

Record this with any figure you quote; numbers from another machine are not
comparable.

| Field | Value |
|---|---|
| Date | 2026-12-20 |
| Commit | `3229c42a37cc23ec8059579454577516577982e4` (working tree had uncommitted changes from concurrent work) |
| rustc | 1.99.1 (58cf8f9c3 2026-10-13) |
| cargo | 1.99.1 (5f94df478 2026-08-27) |
| CPU | Intel Core Ultra 7 255H (16 logical processors) |
| RAM | 31.4 GiB |
| OS | Microsoft Windows NT 10.0.26300.0 (Windows 11) |
| Build | `cargo bench -p trc` (bench profile, optimized) |

Caveat: this was a **single run on a shared machine** that was also compiling
other work, not quiet benchmarking hardware. Criterion flagged outliers in
every group and several confidence intervals are wide. Treat these as
indicative, not as final performance claims.

## Reproducing

```bash
cargo bench -p trc --bench vm_kernels
cargo bench -p trc --bench comparison_kernels
```

`comparison_kernels` needs a release `trc` binary (`cargo build -p trc --release`)
for the native column; without it the native backend is reported as
`not measured`. Results land under `target/criterion/`.

## VM kernels (`vm_kernels`)

Bytecode VM execution only: each program is parsed and analyzed once in setup,
then `bytecode::execute` is timed. Mean per iteration:

| Benchmark | Mean |
|---|---:|
| `fibonacci_recursive` (`fib(18)`) | 2.01 ms |
| `sum_of_squares` (1000 iterations) | 468 µs |
| `string_concat` (500 appends) | 371 µs |
| `arraylist_build_iterate` (2000 add + iterate) | 27.3 ms |
| `hashmap_put_get` (400 put + 400 get) | 9.38 ms |
| `ndarray_nested_loops` (64x64x8) | 13.5 ms |

### VM hot-path pass (2026-12-21)

Three behaviour-preserving changes to the VM call path and string hot path:

- `find_closure_upvalues` no longer scans the whole value stack on every
  call. A `HashSet<u16>` records function indices that have actually been
  instantiated as a closure (`CLOSURE_NEW` / `CLOSURE_NEW_CAPTURED`); for every
  other function the scan is skipped, turning an O(stack depth) walk per call
  into an O(1) lookup.
- Frame setup uses `Vec::resize` instead of a `while push` loop when
  pre-allocating local slots.
- `STR_CONCAT` builds the result with one `String::with_capacity` instead of
  cloning the left operand and possibly reallocating on append.

Raw full-suite runs on the same machine, same session:

| Benchmark | Before | After (run 1) | After (run 2, identical binary) |
|---|---:|---:|---:|
| `fibonacci_recursive` | 2.153 ms | 1.774 ms | 2.204 ms |
| `sum_of_squares` | 430.1 µs | 416.2 µs | 558.3 µs |
| `string_concat` | 356.3 µs | 365.5 µs | 378.0 µs |
| `arraylist_build_iterate` | 2.725 ms | 2.761 ms | 2.915 ms |
| `hashmap_put_get` | 2.302 ms | 2.944 ms | 2.777 ms |
| `ndarray_nested_loops` | 15.844 ms | 19.115 ms | 19.705 ms |

Honest caveat: the machine was shared and concurrently compiling other work,
and the last two rows are the *same binary* run twice - they differ by up to
34% (`sum_of_squares`). Run-to-run variance therefore exceeds any effect of
these changes, so no speedup can be attributed from these numbers. The changes
are kept because they strictly remove work (a per-call stack scan, a push loop,
an extra allocation), not because a delta was measured. A quiet machine is
required to publish a real before/after figure.

## Backend comparison (`comparison_kernels`)

Identical inputs in three implementations: Titrate bytecode (in-process VM),
Titrate native (LLVM-compiled executable), and an equivalent Rust function
(in-process). Outputs are verified against each other before timing.

| Kernel | VM | native | Rust reference | VM / Rust | native / Rust |
|---|---:|---:|---:|---:|---:|
| `sum_of_squares` | 17.8 ms | 29.4 ms | 49.4 ns | 359,000x | 596,000x |
| `water_box` | 12.3 ms | 10.7 ms | 80.6 µs | 153x | 133x |
| `container_iteration` | 30.9 ms | 110.7 ms | 424 ns | 72,900x | 261,000x |
| `string_processing` | 550 µs | 70.7 ms | 336 ns | 1,635x | 210,000x |

How to read this:

- The **native** figure is the wall time of launching the executable once per
  iteration, because the native backend has no in-process execution API. For
  small kernels it is dominated by process launch and runtime startup, which is
  why native is slower than the in-process VM on `sum_of_squares` and
  `container_iteration`. The huge ratios say "startup is expensive", not "the
  compiled code is 600,000 times slower".
- `water_box` is the one compute-heavy kernel (a Lennard-Jones loop with a
  20-step square-root iteration), so its 133x is the most meaningful
  native-vs-Rust number here - though process launch is still part of it.
- The **VM** figure is in-process and includes VM load plus run, but not
  compilation.
- The Rust kernels are heavily optimized (`sum` over a range is auto-vectorized),
  so the comparison is against a strong baseline, as it should be.

## Cross-language baselines

The Criterion suite only compares against Rust. On this machine the C++
(`g++`), Go, Python and Node toolchains were all installed, so the same three
integer kernels were run in each language as one process invocation per
measurement, with `scripts/bench-compare.ps1`.

| Kernel | N | Rust | C++ | Go | Python | Node |
|---|---:|---:|---:|---:|---:|---:|
| `sum_squares` | 100000 | 11.21 ms | 9.27 ms (0.83x) | 12.74 ms (1.14x) | 45.73 ms (4.08x) | 53.61 ms (4.78x) |
| `fib_iter` | 70 | 9.11 ms | 10.49 ms (1.15x) | 11.24 ms (1.23x) | 50.44 ms (5.53x) | 58.89 ms (6.46x) |
| `grid_acc` | 300 | 9.72 ms | 9.27 ms (0.95x) | 13.16 ms (1.35x) | 44.42 ms (4.57x) | 52.44 ms (5.40x) |

Median of 5 process invocations; ratio is language / Rust (lower is faster).
Process startup is included and, on this shared machine, frequently dominates -
especially for the interpreted runtimes - so the Python and Node ratios mostly
measure startup, not compute. Re-runs under different load vary widely.

The brief for this work assumed those toolchains would be absent. They were
present, so they were measured. On a machine where a toolchain is missing,
`bench-compare.ps1` prints that language as **not measured** - it never
estimates:

```powershell
.\scripts\bench-compare.ps1            # all kernels, all available languages
.\scripts\bench-compare.ps1 -Runs 9    # more samples
```

## Not measured

- **`sys_latency` and `native_vs_rust` produce no timings.** They are
  auto-discovered bench targets with Cargo's default `harness = true`, so
  libtest owns `main` and reports `running 0 tests`. Criterion needs
  `harness = false` to record anything. The fix is two entries in
  `trc/Cargo.toml`:

  ```toml
  [[bench]]
  name = "sys_latency"
  harness = false

  [[bench]]
  name = "native_vs_rust"
  harness = false
  ```

  Until then, startup/compile latency and the `native_vs_rust` median table
  cannot be published.
- **No other hardware.** These are one machine's numbers.
- **No JIT numbers.** The JIT tier (`trc --jit`) is not covered by these
  benchmarks. It runs a supported subset of `main` natively and tiers hot
  functions: calls go through a typed dispatcher, and once a function crosses
  50 calls (or loop back-edges) it is recompiled on its own and entered through
  `fn_entry_<id>_t1(i64, ...) -> i64`. Functions that cannot be recompiled keep
  their baseline code and the dispatcher logs why. Timing this tier is future
  work; the tests in `trc/tests/jit_execution.rs` only check that tiered output
  matches the VM.

  Compilation runs on a worker thread, not on the calling thread: crossing the
  threshold enqueues a job, the interpreter keeps running baseline code, and
  the worker publishes the tiered entry address into an atomic slot once the
  code is ready. A dispatch therefore sees either the baseline entry or the
  complete tiered entry, never a partial one.

  **On-stack replacement (OSR) is not implemented.** A loop that tiers up
  mid-call finishes that call in baseline code; the next call enters the
  compiled function. OSR is unsafe without frame-layout changes: baseline and
  tiered code are lowered independently (each with its own `alloca` slots and
  SSA temporaries), the `trc_jit_tick` back-edge call carries no live-value
  metadata, and there is no resumable loop entry that could take a slot array
  and branch to the loop header. Transferring a live frame would need a shared
  canonical slot layout, a map from SSA temporaries to slots at every back
  edge, and a continuation for the rest of the function - a frame-layout
  contract this tier does not have.
