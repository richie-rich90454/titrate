# PLAN - remaining work to close ROADMAP.md

This is the executable plan for everything left after G1. It is ordered by
dependency, and every item states the exact command, the file to touch, the
regression test, and the acceptance criterion. Gate definitions are in
`ROADMAP.md` §23; evidence rules are in `HANDOFF.md`.

Working rules (already established, keep them):

- Windows: always `--jobs 1` for cargo. Linux CI uses 4 jobs.
- Run `cargo clean` after each verified batch to keep the drive under control.
- Every fix needs a named regression test before it is marked done.
- Never claim a gate without a command that ran.

---

## Phase A - Finish G2 (native stdlib parity)

Instrument: `cargo test -p trc --test stdlib_runtest stdlib_runtest_native --jobs 1 -- --ignored --exact`
with `$env:TITRATE_NATIVE_FAILURE_LOG` set. Requires `cargo build -p titrate_native`
(the harness silently skips without `target/debug/titrate_native.lib`).

Last real measurement: 173 failures / 610 files. Known buckets and their
handling:

1. **`JThread_new` ctor arity** (4 files) - `new JThread(closure)` drops the
   closure before the ctor call. Fix `build_this_call_args` in
   `trc/src/codegen/llvm/calls_helpers.rs` so every AST argument is lowered.
   Regression: native-compile `tests/stdlib/src/tests/concurrent/test_thread.tr`.
2. **Optional field access on generic values** (`member access on unknown
   class`) - partially fixed by tuple element typing (`a81645d3`). For the rest,
   extend `infer_expr_type` for the remaining expression forms named by the
   error (it now reports the field and expression).
3. **Missing native bridges** - add the name to `lookup.rs`, a function in the
   matching `natives/*.rs`, a `titrate_native` wrapper, regenerate the header
   (`pwsh scripts/gen-header.ps1`), and run `cargo test -p trc --test native_registry`.
   Known: `Ws_connect`, `Fs_deleteFile`, `Dir_mkdir`, `File_writeText`.
4. **Shift width errors** (`BitShl` amount exceeds operand width) - mask the
   shift amount (like `wrapping_shl`) in `step_stack_arith.rs` and the LLVM
   lowering.
5. **LLVM module verification failures** (2 files) - read the verifier message,
   fix the IR shape (historically a cross-function argument reference from
   closure/comparator lowering).
6. **Call target bucket** (17) - callee shapes the LLVM backend rejects
   (`f().g()`, `list[i]()`). Lower them as closure calls: evaluate the callee to
   a closure value, then indirect call through its fn pointer.
7. **Container mismatch `{i64,ptr}` vs `{ptr,ptr}`** (9) - unify the array/fat
   pointer representation at the marshalling boundary in `native_bridge.rs`.
8. **Generic-class vtable missing methods** (3) - ensure the interface default
   body is compiled before the vtable is finalized (`vtable.rs`).

Acceptance: the parity harness exits 0 with an empty failure log, then
un-ignore `stdlib_runtest_native` and drop `continue-on-error` from CI.

---

## Phase B - Compiler/VM audit leftovers

- **Compound assignment double evaluation** (`x += y`, `x++` clone the LHS):
  introduce a compound-assign AST node or lower through a temp in
  `parser/expressions.rs`; regression: `arr[i()] += 1` evaluates `i()` once.
- **Closure equality ignores upvalues** (`step_cmp_logic.rs`): compare the
  captured cells too, or document the identity semantics; regression in
  `value_impl.rs` tests.
- **TIR call lowering** (`tir/lower.rs`): the lowerer has no module context, so
  `Module.method` cannot be resolved there. Either pass the module tables into
  `Lowerer` or keep the documented single-program pass and exclude module calls
  from TIR. Decide once and record in the module docs.
- **Vast/Uvast arithmetic in the LLVM backend** still goes through i64 in the
  native fallbacks; verify against the interpreter's 128-bit path.

---

## Phase C - LLVM/WASM audit leftovers

- **Skeleton vtable index**: force `compile_class_decl` before using a class's
  vtable, or make skeleton method order a prefix of the final order.
- **Interface default body via concrete receiver** (`emit_virtual_call`
  typed-zero fallback): resolve interface defaults before returning a zero.
- **Region allocations leak**: register cleanup for `region.alloc` results when
  region semantics are enabled.
- **WASM `is` for classes**: mirror the VM's prefix/suffix class matching (the
  primitive half is fixed).
- **WASM `is` handle path** and `MemoryResource` interface degradation: same
  family, fix with the VM semantics as the reference.

---

## Phase D - G5 (published benchmarks)

- Hardware-fixed run: `cargo bench -p trc --bench vm_kernels` and
  `--bench native_vs_rust` on the target machine, three times each.
- Record the medians (not bests) in `HANDOFF.md` with the toolchain version.
- Publish the table in `docs/guide/benchmarking.md` (methodology is already
  written there). Losses must be shown, not hidden.
- Acceptance: the table exists with real numbers and the 10-20% native target
  is either met or honestly reported as not met.

## Phase E - G7 (reference-list coverage)

- Collections: `docs/collection-coverage.json` already shows 70/70 entries
  `implemented`; regenerate and confirm zero `missing`/`partial`.
- Data/science: write the NumPy top-level reference list as data, extend
  `scripts/gen-stdlib-coverage.ps1` to emit per-entry status for it.
- Network/async, System/OS: same treatment with the CPython/Java lists from
  `ROADMAP.md` §22.
- Acceptance: every reference list has a generated status table with zero
  `missing` outside approved exclusions.

## Phase F - G8 (graphics/audio)

- `demos/graphics_audio_demo.tr` exists; run it on Windows and Linux.
- Add a headless render check (render to a buffer, compare a pixel hash) so it
  can be a CI test, not just a demo.
- Acceptance: the demo and its check pass on both platforms.

## Phase G - G9 (ML)

- `demos/ml_benchmark.tr` exists; add deterministic timing-free assertions
  (loss decreases, clusters separate) as a CI test.
- Acceptance: the benchmark trains and infers on pure `.tr` NDArray.

## Phase H - G10 (QEMU kernel boot) - needs a user step

Blocked until QEMU is installed (`winget install qemu` or equivalent).

Steps once available:

1. Add a `titrate_rt` freestanding target: `--target x86_64-unknown-none`,
   linker script, `_start`, panic handler, `-nostdlib` (the runtime pieces in
   `trc/src/freestanding/` already exist).
2. Produce a multiboot2 image: `trc --target x86_64-unknown-none examples/kernel.tr`
   with the boot stub.
3. Boot: `qemu-system-x86_64 -kernel target/kernel -serial stdio -display none`,
   and assert the serial output contains the kernel's banner.
4. Acceptance: the serial log from a real QEMU boot is recorded in `HANDOFF.md`.

## Phase I - Close out

- Full gate: `cargo build --all --jobs 1`, `cargo clippy --all --jobs 1 -- -D warnings`,
  `cargo test --all --jobs 1`.
- Update `HANDOFF.md` and `ROADMAP.md` with the final counts and dates.
- Merge the PR only after every gate above has evidence.
