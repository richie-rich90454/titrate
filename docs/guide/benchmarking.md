# Benchmarking

The `trc` crate ships a Criterion benchmark suite under `trc/benches/`. It has
two jobs: track the bytecode VM on fixed workloads, and compare the Titrate
backends against equivalent Rust kernels. Every kernel verifies its output
before any timing runs, so a benchmark that reports a number also proved that
the number came from correct work.

This page documents the suite as it exists in the source. Published figures
live in [Benchmarks](./benchmarks).

## Prerequisites

Nothing beyond a normal Rust toolchain is needed for the VM and latency
benches. The native comparisons additionally need:

- LLVM 23 available to the build (`llvm-sys` is pinned to LLVM 23).
- A release `trc` binary: `cargo build -p trc --release`.
- A native runtime library: `cargo build -p titrate_native --release`.

If the native prerequisites are missing, the native backend is skipped and
reported as `not measured`; the suite never substitutes a guess.

## The benchmark targets

| Target | File | Measures |
|---|---|---|
| `vm_kernels` | `trc/benches/vm_kernels.rs` | Bytecode VM execution of fixed Titrate programs |
| `sys_latency` | `trc/benches/sys_latency.rs` | VM startup and per-stage compile latency (no timings recorded yet - see below) |
| `native_vs_rust` | `trc/benches/native_vs_rust.rs` | Titrate native vs equivalent Rust kernels (no timings recorded yet - see below) |
| `comparison_kernels` | `trc/benches/comparison_kernels.rs` | Bytecode, native, and Rust over identical inputs |

`vm_kernels` and `comparison_kernels` are declared with `harness = false` in
`trc/Cargo.toml`, so they record Criterion timings. `sys_latency` and
`native_vs_rust` are auto-discovered with the default `harness = true`: libtest
owns `main` and they report `running 0 tests`, timing nothing. Adding
`[[bench]]` entries with `harness = false` for those two enables the
measurements described below.

### `vm_kernels`

Each benchmark embeds a Titrate source string, parses and analyzes it once in
setup, then measures only `bytecode::execute` on the analyzed program. The
measured region is VM execution, not source loading. Workloads:

- `fibonacci_recursive` — naive recursive Fibonacci (`fib(18)`).
- `sum_of_squares` — a 1000-iteration `while` loop accumulating `i * i`.
- `string_concat` — 500 iterations of string concatenation.
- `arraylist_build_iterate` — build a 2000-element `ArrayList<int>`, then iterate it.
- `hashmap_put_get` — 400 `HashMap<string, int>` puts followed by 400 gets.
- `ndarray_nested_loops` — a 64×64×8 triple-nested integer loop.

### `sys_latency`

Runs three verified workloads (`hello`, `loop_2000`, `decl_64`) and splits
latency into Criterion groups:

- `startup_latency` — `vm_new`, plus `vm_new_and_load` per workload. Loading
  compiles a fresh program each iteration but times only VM construction and
  `load_program`.
- `compile_latency` — `lex`, `parse`, `analyze`, and `bytecode` per workload,
  each isolated from the others.
- `pipeline_latency` — `compile_and_run` (pre-analyzed program executed) and
  `source_to_output` (full source-to-output path) per workload.

### `native_vs_rust`

Three kernels (`sum_squares`, `fib_iter`, `grid_acc`) each have a fixed input
and a single integer output. Before timing, the bytecode output and the
compiled native executable output must both match the Rust kernel exactly.
Criterion groups time the Rust function and the native executable; afterwards
the bench prints median-based losses to stdout (5 samples per backend). This
only happens once the target runs under Criterion - with the current
`harness = true` it reports `running 0 tests`.

The native measurement includes process launch, because the native backend has
no in-process execution API to measure instead.

### `comparison_kernels`

Four kernels (`sum_of_squares`, `water_box`, `container_iteration`,
`string_processing`) run in three implementations over identical inputs:
Titrate bytecode, Titrate native, and an equivalent Rust function. Outputs are
compared before timing (floating point with a relative tolerance). Native
compilation happens in setup, outside the measured region. The bytecode
measurement times VM load and run; the native measurement includes process
launch.

`scripts/bench-comparison.ps1` wraps this target and prints a table that
includes the losses against Rust.

## Running

Run the whole suite:

```bash
cargo bench -p trc
```

Run one target (timings are recorded only for the `harness = false` targets):

```bash
cargo bench -p trc --bench vm_kernels
cargo bench -p trc --bench comparison_kernels
cargo bench -p trc --bench sys_latency        # currently 0 tests
cargo bench -p trc --bench native_vs_rust     # currently 0 tests
```

Compile without running (what CI uses to catch breakage):

```bash
cargo bench -p trc --no-run
```

### Filtering

Pass a substring after `--` to run only matching benchmarks. Criterion matches
against the benchmark id, which includes the group and the function name:

```bash
cargo bench -p trc --bench vm_kernels -- fibonacci
cargo bench -p trc --bench sys_latency -- compile_latency
cargo bench -p trc --bench comparison_kernels -- water_box
```

### Smoke mode

`--test` runs each Criterion benchmark once without recording timings. This is
the mode CI uses:

```bash
cargo bench -p trc --bench vm_kernels -- --test
```

The comparison and latency benches also honor environment variables:

- `TITRATE_BENCH_SMOKE=1` verifies kernel outputs only, no timings.
- `TITRATE_BENCH_NO_NATIVE=1` skips the native backend entirely.

```bash
TITRATE_BENCH_SMOKE=1 cargo bench -p trc --bench comparison_kernels
```

On Windows PowerShell, set them with `$env:TITRATE_BENCH_SMOKE = "1"` first.

## Reading results

Criterion writes results under `target/criterion/<group>/<benchmark>/`, with
the latest run in `new/estimates.json`. The repo ships four helpers:

- `scripts/bench-report.ps1` aggregates `new/estimates.json` files into a
  Markdown table with environment metadata (commit, toolchain, OS, CPU, RAM).
  Filters: `-Since`, `-Group`, `-Benchmark`; `-OutFile` writes the report.
  As of Criterion 0.8 this script matches nothing: 0.8 stores the mean as
  `mean.point_estimate` (values always in ns) while the script reads
  `mean.estimate`, so `estimates.json` must be read directly until the script
  is updated.
- `scripts/bench-gate.ps1` is the regression gate: it runs one bench target
  and compares every mean against a committed baseline (see
  [Regression gate](#regression-gate)).
- `scripts/bench-comparison.ps1` runs `comparison_kernels` and prints a
  per-kernel table with losses against Rust. Flags: `-Smoke`, `-CompileOnly`,
  `-NoNative`.
- `scripts/bench-compare.ps1` measures the same integer kernels in Rust, C++,
  Go, Python and Node (whichever toolchains are installed) and prints a
  Markdown table. A missing toolchain is reported as `not measured`. Flags:
  `-Runs`, `-Kernel`, `-KeepSources`.

```powershell
.\scripts\bench-comparison.ps1
.\scripts\bench-comparison.ps1 -Smoke
.\scripts\bench-compare.ps1 -Runs 9
.\scripts\bench-report.ps1 -Group comparison_kernels -OutFile .\bench-report.md
```

Loss is reported as `mean / baseline`, where the baseline is the Rust
benchmark (or, for `bench-report.ps1`, the first benchmark in each group whose
name matches `-BaselineToken`, default `rust`).

## CI archiving

Two workflows touch the suite; neither publishes timing numbers.

- `.github/workflows/bench.yml` runs on pull requests and manual dispatch. It
  installs LLVM 23, compiles every bench target, smoke-runs each one with
  `-- --test`, and runs `scripts/bench-gate.ps1` for `vm_kernels` and
  `comparison_kernels` in report-only mode.
- `.github/workflows/nightly-perf.yml` runs nightly (and on dispatch). It does
  the same smoke run with output captured to `bench-smoke.log`, then uploads
  that log as the `nightly-bench-smoke-log` artifact.

CI archives raw smoke output only. Real numbers are not produced or posted by
CI, so a green CI run says the benchmarks still build and pass, not how fast
anything is. The gate job is report-only for the reason described in the next
section.

## Regression gate

`scripts/bench-gate.ps1` implements the continuous benchmark regression gate
(ROADMAP Phase 3, ~5% threshold). It runs one bench target, reads the fresh
`new/estimates.json` files, and compares each benchmark's mean against a
committed baseline:

```powershell
.\scripts\bench-gate.ps1                                  # vm_kernels, 5% threshold, gating
.\scripts\bench-gate.ps1 -Bench comparison_kernels -ReportOnly
.\scripts\bench-gate.ps1 -Threshold 10 -ExtraArgs '--measurement-time 2'
.\scripts\bench-gate.ps1 -UpdateBaseline                   # re-record the baseline
```

The baseline lives in `trc/benches/baseline.json`: per benchmark id (the
Criterion directory path, e.g. `comparison_kernels/sum_of_squares_rust`) it
stores `mean_ns` and `std_error_ns`, alongside the commit, toolchain, OS and
timestamp it was recorded with. `-UpdateBaseline` merges the current run into
the file, keeping entries for benchmarks that did not run, and writes UTF-8
without a BOM so any JSON reader accepts it.

A benchmark is a **regression** only when both hold:

1. the mean is slower by more than `-Threshold` percent, and
2. the slowdown is larger than the combined 2-sigma uncertainty,
   `2 * sqrt(se_new^2 + se_base^2)`.

The second condition is the noise tolerance. Criterion already runs many
samples per benchmark, so its standard error says how sure the estimate is: a
6% delta with 8% error bars is reported as noise, not as a failure. A
benchmark that was slower but not significantly so is annotated as
`slower (within noise)`. Benchmarks missing from this run are listed as
`not measured`; benchmarks without a baseline entry are listed as `new`.
`-ReportOnly` never fails: regressions become GitHub `::warning::`
annotations instead of `::error::`.

Absolute timings are machine-specific. A baseline recorded on one machine
does not describe another, so the gate is only meaningful on hardware of the
same class as the recording. That is why `bench.yml` runs it with
`-ReportOnly` on GitHub's shared runners (their CPU and neighbor load vary),
and why the committed baseline should be re-recorded with `-UpdateBaseline`
on whatever fixed machine is used for real gating (self-hosted runner or a
quiet developer machine). Dropping `-ReportOnly` makes the script exit 1 on a
gated regression, which is what a fixed-hardware job should do.

## Comparing against Rust baselines

`native_vs_rust` and `comparison_kernels` are the baseline comparisons. Both
run the Rust equivalent in-process and the Titrate native path as a
subprocess, so the native figure includes process launch overhead. Keep that in
mind when a small kernel looks slower than it is: for tiny workloads, launch
cost can dominate. The bytecode figure is the in-process VM cost.

To compare fairly, run all implementations in the same invocation (as these
benches do), on the same machine, with the same toolchain, and quote the
environment with the result.

## Interpreting losses

Each kernel stresses something different, so a loss points at a different
part of the stack:

- `sum_of_squares` / `grid_acc` / `ndarray_nested_loops` — tight arithmetic
  loops. A large loss here is per-iteration VM dispatch and boxed-value
  overhead, the cost the native backend is meant to remove.
- `fibonacci_recursive` / `fib_iter` — function call and recursion. A loss
  here points at call setup, frame handling, and dispatch.
- `arraylist_build_iterate` / `container_iteration` / `hashmap_put_get` —
  native container calls plus VM/native boundary crossings.
- `string_concat` / `string_processing` — allocation and string operations per
  iteration.
- `water_box` — floating-point math (a Lennard-Jones loop with a 20-step
  square-root iteration). A loss here is arithmetic and float handling.
- `sys_latency` groups isolate lexer, parser, analyzer, and bytecode compiler,
  so a regression can be attributed to one stage instead of the whole pipeline.

A single sample is noise. Prefer medians across several runs, and treat a loss
that only appears on one machine or one toolchain as unconfirmed.

## Publishing numbers

The G5 roadmap item is to publish **real** benchmark numbers, and that
requires a deliberate process:

1. Run the suite on fixed, quiet hardware (no other heavy processes, stable
   CPU frequency, plugged in).
2. Run it several times and take the median, not one sample.
3. Record the medians in [Benchmarks](./benchmarks) together with the full
   environment: CPU model and core count, RAM, OS and version,
   `rustc --version`, Titrate commit SHA, and the exact command and flags used.
4. State which backends were measured and which were `not measured`, and why.

Never invent numbers, and never copy a figure from another machine, toolchain,
or commit as if it were current. Every number in the docs must trace back to a
real Criterion `estimates.json` (or the printed median table) produced by an
actual run. If the native prerequisites are unavailable, the honest result is
`not measured`, not an estimate.
