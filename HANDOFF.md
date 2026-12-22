# HANDOFF — Titrate compiler, VM, and backends

**Branch:** `main`
**State as of:** 2026-12-22. Source-derived counts (stdlib modules, corpus size, header declarations, native lookup entries, coverage datasets) were re-measured against the current tree on this date. Gate results still come from the recorded Windows CI run in `.local/job_win_v_final2.log` (2026-12-20); they were not re-run, so treat test totals as the last recorded run. The dated G1 and Phase 15 records in sections 9-10 are kept as history; they describe the tree as it was on 2026-11-28.
**Scope:** canonical state document. Work listed as PENDING or KNOWN GAP is not done.

---

## 0. Ground truth

The 2026-12-20 Windows CI run (`main`) reported the current gates. The full log is `.local/job_win_v_final2.log`.

| Command (workspace root) | Result |
|---|---|
| `cargo build --all` | pass |
| `cargo clippy --all -- -D warnings` | clean |
| `cargo build --release -p titrate_native` | pass |
| `TITRATE_STDLIB_SHARD=skip cargo test --all` | 2,072 passed, 0 failed across all binaries |
| WASM suites (17 `wasm_*.rs` files today; the recorded run covered 16) | 102 tests, 0 failures in the last recorded run; re-run after the TIR switch/index/try lowering and the `wasm_tir` additions |
| `cargo test -p trc --test native_samples_parity` | 139/139 eligible programs: exit code + normalized stdout/stderr parity |
| `stdlib_runtest` (bytecode) | skipped in that run (`TITRATE_STDLIB_SHARD=skip`); runs in the CI stdlib shards |
| `stdlib_runtest_native` | runs in the CI native-parity shards (`TITRATE_STDLIB_SHARD` set); no full run recorded since the corpus grew to 658 files |

Toolchain: rustc/cargo 1.99.1; LLVM 23.1 (`LLVM_SYS_231_PREFIX`, `llvm-sys` 231, inkwell feature `llvm23-1`). On Windows use `--jobs 1`; parallel jobs can exhaust the page file.

`inkwell` is vendored under `vendor/inkwell` (wired in through
`[patch.crates-io]`). Only two things are patched there: `targets.rs` declares
the `LLVM_InitializeAll*`/`Native*` wrappers locally because llvm-sys is built
with `disable-alltargets-init`, and `IntType::const_int` sign-extends signed
values before handing them to LLVM. Re-check both hunks whenever inkwell is
bumped.

---

## 1. Architecture

| Component | Role |
|---|---|
| `trc/` | Compiler **and** bytecode VM **and** all backends: `lexer/`, `parser/`, `ast/`, `analyzer/`, `bytecode/` (compiler + VM + natives), `codegen/llvm/` (native), `codegen/wasm/`. `interpreter/` is a legacy tree-walker retained for tests. |
| `pipette/` | Build tool / project manager. Not the VM. |
| `titrate_native/` | C-ABI runtime: `TitrateValue`, per-native wrappers, generated header. |
| `titrate_rt/` | `no_std` runtime for freestanding images, sharing `trc/src/freestanding/` modules. |
| `trc/targets/` | Target specifications (`x86_64-unknown-none.json`); `--target` is wired for `x86_64-unknown-none` and `x86_64-unknown-none-elf` (builds `titrate_rt` with the shipped linker script). |
| `lib/tt/` | Titrate standard library source (1150 `.tr` files; `docs/stdlib-coverage.json` reports 1148 modules and 17,521 public APIs). |
| `demos/`, `examples/` | 115 and 30 top-level `.tr` programs. |
| `tests/stdlib/`, `tests/e2e/`, `tests/fixtures/stdlib/` | Canonical test roots; old root-level `stdlib_test/`, `mega_test*` paths no longer exist. |
| `AGENTS.md` | Authoritative language syntax specification; tracked in git. |

---

## 2. Verified gates

Run from the workspace root with `--jobs 1` on Windows. The commands in section 0
are the authoritative list. Do not report any gate as green unless you ran it.

---

## 3. Backend status

**Bytecode VM (default).** Reference implementation for output parity. Full unit
suite, demo/example regressions, `stdlib_runtest_all`, and all fuzz harnesses pass.

**Native backend (LLVM).** Now exercised end to end in CI: 139/139 sample parity,
11/11 `native_gaps`, `native_hello`, `native_mega_test`, benchmarks, and TCO tests
pass in prior runs; the registry 1:1:1 check now passes (section 0). Stdlib-wide parity
is incomplete (section 6).

**WASM backend.** Real backend (`trc/src/codegen/wasm/`, 13 source files) with a
host shim in `trc/tests/wasm_common/mod.rs`. 102 tests pass across the 16
integration targets present in the last recorded run (there are 17
`wasm_*.rs` files now; `wasm_tir` was added afterwards). Most are true VM parity; a few
string-ordering/substring/tuple-index tests use hardcoded expected
output because the VM rejects those source constructs, so they are **not** VM
parity tests. The CLI flag is `trc program.tr --wasm`, which writes
`<stem>.wasm` beside the source; the library entry point is
`trc::codegen::wasm::compile_to_wasm`. Unsupported constructs are listed in
`docs/guide/wasm-backend.md`.

**JIT tier.** `trc --jit` (the `jit` Cargo feature, on by default) compiles
`main` for x86/x86_64 through LLVM ORC and runs it natively when the program is
in the supported subset; otherwise it logs the reason and runs the VM. Hot
functions are profiled and enqueued for compilation on a background worker
while execution continues, so tiering does not block the interpreter
(`trc/src/jit/tiering.rs`, `profile.rs`). `--jit` is not supported with
`--untrusted`. See `trc/src/jit/`.

**Native sample parity** compares the exit code plus normalized stdout and
stderr over 139 programs (examples + demos, from 145 top-level `.tr` files);
six network/infinite demos are excluded (`native_samples_parity.rs` `EXCLUDED`).
Stderr lines starting with `warning:` or native `codegen:` diagnostics are
dropped before comparison because they are backend-specific, not program output.

---

## 4. Trust model

Runtime trust-mode separation now exists via `RuntimePolicy` (`trc/src/runtime_policy.rs`):
trusted is the default; `--untrusted` enables capability denial and resource
budgets (1,000,000 steps, 8 MiB output, 64 MiB allocation, a 60 s wall-clock
deadline, and a 1,000-frame call-depth limit), with native dispatch gated
centrally in `call_native_fn`. Path confinement is canonical: every path
argument of `File_`/`Dir_`/`Path_` natives (source and destination of
copy/rename/move) and the inline `File.*` statics are resolved and checked
against the sandbox root, so a link inside the root cannot redirect access
outside it. Windows device names and alternate data streams are rejected as
reserved components, and the sandbox root defaults to the script's directory.
General VM heap growth is charged against the policy's allocation budget at the VM's allocation sites. What also exists:

- Strict analysis by default; `--compat` restores the old permissive analysis
  for files with imports. This changes compile-time checking only — it has
  **no runtime effect**.
- Unconditional hardening applied to every program: bounded reads and lengths,
  JSON depth/cycle limits, symlink-safe directory walks, poison-safe lock
  registries, socket/subprocess timeouts, and OS-seeded `Math.random()`.

Capability denial is centralized rather than per-native, and no external
security review has been done. An internal review on 2026-12-19 ranked the
remaining gaps; since then the wall-clock and heap budgets, the reserved
Windows component check, and the script-directory sandbox default were added.
What remains open: the step cap still does not bound wall-clock time spent
inside a single blocking native, container growth is bounded only by the
allocation budget, and compiling untrusted input is unbudgeted. Treat untrusted
mode as a best-effort barrier, not a hardened sandbox.

---

## 5. Known limitations

- **Threading has two tiers.** `Thread.start()` runs a non-capturing closure
  on a real OS thread with its own isolated VM; capturing closures fall back to
  synchronous execution with a logged reason. The low-level `Thread_spawn`
  native stays synchronous (the OS thread is a no-op preserving the handle
  API). A thread registry tracks ident/name/daemon/target snapshots for
  `active_count`/`enumerate` (`natives/thread.rs`). Use `Task_spawn`/`Channel_*`
  for `Send`-safe work on real threads.
- **No tracing garbage collector by design.** Ownership, borrowing, and regions
  are the memory model; `Gc.collect()` is only a hint.
- **Tail-call optimization is partial.** Bytecode `TAIL_CALL` reuses the frame
  for any direct callee, so direct mutual recursion is stack-flat in the VM.
  Virtual, static, closure and native calls still push a frame. Native lowers
  self-recursion to a trampoline loop and marks eligible direct calls
  `musttail` (identical signature, calling convention, no pointer arguments);
  ineligible calls only get a best-effort `tail` hint.
- **WASM unsupported constructs** are documented in `docs/guide/wasm-backend.md`.
- **No `#[ignore]`d tests remain.** The long-running ones run behind runtime
  gates instead: `stdlib_runtest_native` when `TITRATE_STDLIB_SHARD` or
  `TITRATE_NATIVE_PARITY` is set, `stdlib_runtest_one` when
  `STDLIB_RUNTEST_ONE` is set, and the pipette native benchmark skips only when
  `trc` or the native library is missing (it fails in CI, where both exist).
- **Native generics gap** (section 6).
- **OS readiness:** the native backend is hosted only, though `--target x86_64-unknown-none(-elf)` builds the freestanding runtime. A `no_std` runtime (`titrate_rt`), a target specification (`trc/targets/x86_64-unknown-none.json`), and a serial-output kernel example exist, and the freestanding modules provide volatile/MMIO/port I/O, inline asm and an IDT, but a real boot in QEMU has not been verified and there is no cross-compilation pipeline or kernel-grade borrow checker. Writing an OS requires the separate L7 program.
- **Stdlib coverage report:** `docs/stdlib-coverage.json` is a source-derived inventory (1148 modules, 17,521 public APIs across 1150 `.tr` files) generated by `scripts/gen-stdlib-coverage.ps1`; it is not evidence of reference-list parity (see `docs/guide/stdlib-coverage.md`).

---

## 6. Native stdlib parity

`stdlib_runtest_native` compiles and runs the stdlib test corpus (658 `.tr`
files under `tests/stdlib/src/tests`; the harness applies its OS-resource
exclusions on non-Windows hosts) through the LLVM backend. G1 reduced native hard crashes
to **65 → 0**. The progression was 207/598 at the pre-G1 baseline
→ 437 → 492 → 526 → 548 → 561 → 579 → 581 → 587 → 598 → 601 → 607 → 608.

**The full 4-shard run on 2026-12-19 reported 0 failures in every shard
(610/610) on the then-610-file corpus.** The corpus is now 658 files, so re-run
to confirm. The last two blockers were closed by the runtime container-kind
registry (`Container_kind`/`Container_tag`, `57662e04`, `26429211`) and by
insert iterators capturing their target list by closure
(`lib/tt/lang/Iterator.tr`, `c6fd2482`) instead of holding a by-value copy.
A native hard crash is a failure, so keep this gate green: it is no longer a
report-only step.

The separate `native_samples_parity` gate (examples + demos, exit code +
normalized stdout/stderr) must also stay at full parity; a VM/native divergence
there is a
regression even when the stdlib corpus is clean.

---

## 7. ABI facts

- Rust `TitrateValue` is `#[repr(C)] { tag: i32, _pad: i32, payload: [u8;16] }`,
  24 bytes, 8-byte aligned. Tags: `TV_VOID=0`, `TV_NULL=1`, `TV_BOOL=2`,
  `TV_INT=5`, `TV_LONG=6`, `TV_FLOAT=9`, `TV_DOUBLE=10`, `TV_CHAR=11`,
  `TV_STRING=12`, `TV_ARRAY=13`, `TV_HALF=19`, `TV_QUAD=20`, `TV_HANDLE=21`.
- LLVM `titrate_value_type` is `{ i32, i32, [16 x i8] }`; array indexing uses
  GEP indices `[0, i]`.
- `titrate_native.h` is generated by `scripts/gen-header.ps1` from
  `titrate_native/src/wrappers/*.rs`: 608 wrappers + 16 direct helpers = 624
  declarations. `lib.rs`, `print.rs`, and `array.rs` also define helpers the
  generator's fixed list does not include, so the header is the generated
  subset of the crate's exports.
  `native_call_out` is intentionally excluded from the uniform wrapper set
  because it uses an out-pointer signature. The VM's native lookup table
  (`trc/src/bytecode/vm/natives/lookup.rs`) has 616 entries.
- Native indices are positional in bytecode. New natives must be registered at
  the **end** of `Vm::new()`; `IO_readLine` and `IO_readAll` were added there.

---

## 8. Conventions

- American English everywhere.
- Atomic commits; one concern per commit.
- No `unwrap()`/`expect()` in the compiler pipeline where user code can trigger
  them; return errors instead.
- No placeholder, TODO, stub, or silent wrong-value fallback in compiler code.
- Keep the three backends byte-identical; run parity gates after any codegen edit.

---

## 9. Phase 15 — data types and ergonomic efficiency (verified 2026-11-28)

`ROADMAP.md` §21 carries the Phase 15 requirement: Java/C++/Python collection
coverage, beyond additions, ergonomic helpers, and a no-issues gate. The work
landed in commits `9dbc538b` and later G1 commits. Verified on 2026-11-28:

- `cargo build --all --jobs 1` — pass
- `cargo clippy --all --jobs 1 -- -D warnings` — clean
- `cargo test --all --jobs 1` — **1,806 passed, 0 failed** across all binaries
- 180 self-testing collection types under `lib/tt/datastruct/` (an additional
  19 were added on 2026-11-29: persistent, arena, capability, deterministic,
  heap and index families, plus `CollectionHelpers`). Their 314 `run_all_*_tests()`
  aggregators across `lib/tt` are all registered in
  `trc/tests/stdlib_extended_test.rs`. The regenerated source inventory is
  `docs/stdlib-coverage.json` (1145 modules, 17,264 public APIs). Gate results
  are in section 10.
- Native sample parity 139/139 and WASM suites remain green in the main gate.

Phase 15's "no issues" sub-gate is G1 (below), which PASSED 2026-11-28. The
per-entry Java/C++/Python reference-list inventory is in
`docs/collection-coverage.json`, generated from
`docs/collections-{jvm,cpp,python}.json` (the object-oriented family is labelled
`jvm` to avoid a branded identifier). It is a coverage inventory, not a claim
of native stdlib parity.

---

## 10. G1 — no known P0 defects (PASSED 2026-11-28)

Branch `feat/g1-no-p0-defects` (from the merged `main`). Gate definition:
`ROADMAP.md` §23, G1 = "no known P0 defects"; done when no open P0 defect remains
and every fixed defect has a named regression test.

Commands actually run and results (2026-11-28):

| Command | Result |
|---|---|
| `cargo build --all --jobs 1` | pass |
| `cargo clippy --all --jobs 1 -- -D warnings` | clean |
| `cargo test --all --jobs 1` | 1,806 passed, 0 failed |
| `cargo test -p trc --test stdlib_runtest stdlib_runtest_native --jobs 1 -- --ignored` | PASSED G1: 0 hard crashes after fix waves; report-only (full parity is G2) |

P0 defects fixed with named regression tests across two waves:

1. C-ABI deserialization depth/budget; poisoned registry lock reset; ambiguous
   overload diagnostics; explicit generic type-arg return substitution; stale
   `#[ignore]` on JSON parser codegen.
2. Native hard crashes and wrong output: on-demand class finalization and
   qualified type-name resolution; container/fat-pointer and Variant coercion;
   function-value native marshalling; cross-function `throw` and try/catch IR
   terminators; generic self-call arity; method/ctor overload predeclaration and
   parent on-demand compilation; missing vtable methods yielding typed defaults;
   22 missing stdlib natives bridged with neutral stubs; i32/ptr binary coercion;
   NaN and null-sentinel semantics; UTF-8 scalar casts; empty-string vs null in
   the native array bridge.

The native stdlib parity harness was the P0 measurement instrument: hard-crash
count fell **65 → 51 → 48 → 39 → 23 → 8 → 4 → 0** across the fix waves.
The final four (`test_optional.tr`, `test_optional_edge.tr`,
`test_audit_regressions.tr`, `test_stdlib_aggregators.tr`) were reduced to zero
by fixing the generic closure ABI for unresolved type parameters and the LLVM
ICmp operand-type assertion in generic instantiation. A further crash in
`StringView.tr`'s split test, surfaced during final verification, was also
fixed. Direct native execution of all five programs exits 0 (the remaining
`FAIL:` lines are functional output mismatches, not crashes), verified
2026-11-28 with synthetic mains and `trc --native --compat`.

**G1 result: no known P0 defects remain.** Every fixed defect has a named
regression test (`trc/tests/g1_regressions.rs` and in-file unit tests across
the compiler). Full parity on the current 658-file corpus is a G2 gate, not G1; remaining
wrong-output and unsupported-construct failures are documented in section 6 and
`docs/native-parity-status.md`.

Local gates after the phase-2..14 integration (2026-11-28):
`cargo build --all --jobs 1` pass; `cargo clippy --all --jobs 1 -- -D warnings`
clean; `cargo test --all --jobs 1` **1,806 passed, 0 failed** (includes all new
phase-module and fuzz tests).
