# Changelog

All notable changes to Titrate are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html)
with the pre-1.0 caveats described in `docs/guide/stability.md`. Entries are
grouped by release; the language, the standard library, the `trc` CLI and the
`pipette` build tool are versioned together.

## [Unreleased]

### Added

- `trc repl`: an interactive REPL with `:help`, `:quit`, `:clear` and `:load`
  commands that replays accepted history to rebuild session state.
- `trc dap`: a Debug Adapter Protocol server over stdio, with breakpoints,
  stepping and snapshots.
- Language server extras: rename (with prepare-rename), code actions, and
  inlay hints alongside the existing diagnostics, hover, completion,
  go-to-definition, symbols and references.
- `pipette lock` (and `lock --check`) for `Titrate.lock`, plus `pipette sbom`
  to emit a CycloneDX SBOM from the lockfile, and `pipette build --wasm` to
  produce `build/wasm/<package>.wasm`.
- Isolated concurrency: `Task_spawn`/`Task_join` run tasks in fresh VMs on
  their own OS threads, and `Channel_new`/`send`/`receive`/`close` move
  `Send`-safe values between them.
- The `await` protocol: `await f` lowers to `Future.awaitResult()` for eager
  futures with no suspension.
- Runtime budgets: untrusted runs get step, output, allocation, wall-clock and
  call-depth limits, with the sandbox rooted at the script's directory.
- Windows graphics/audio host backends (Win32 window, `winmm` wave output) and
  headless PNG (`ImageWriter`) and WAV (`WavWriter`) output.
- `trc --target <triple>` builds the freestanding runtime for a target triple.
  `x86_64-unknown-none` and `x86_64-unknown-none-elf` go through
  `targets::plan_freestanding_build` and compile `titrate_rt` with the shipped
  linker script; other triples are rejected with the target validator's
  diagnostic.
- `docs/guide/stability.md`: versioning and deprecation policy, stability
  tiers, and the 1.0 checklist derived from the roadmap gates.
- `scripts/release.ps1`: deterministic release build of `trc`, `pipette` and
  `titrate_native`, a `SHA256SUMS` file, and printed (not executed) signing
  steps.
- `CHANGELOG.md` discipline (this file).

### Changed

- `ArrayList` and `HashMap` natives mutate their shared backing storage in
  place instead of cloning it per operation. Benchmark numbers are
  machine-specific; compare them on one machine only.

### Fixed

- The JIT falls back to the VM with a logged reason instead of failing
  silently when a program is outside the supported subset.


## [0.3.0-alpha] - 2026-12-21

This entry summarizes the work accumulated since the first baseline; the
project did not keep a changelog before this release.

### Added

- LLVM 23 native backend with an ORC-backed JIT tier (`trc --jit`), including
  `inkwell`/`llvm-sys` integration and a generated native wrapper header.
- WebAssembly backend with parity work for strings, tuples, `null`, ranges and
  indirect calls.
- TIR: a typed intermediate representation with interned names, field and
  method slots, monomorphized generics, and capability tags shared by the
  backends.
- Freestanding substrate: target validation, a target specification JSON, the
  `titrate_rt` `no_std` runtime, a multiboot2 stub, and a linker script.
- Untrusted runtime mode (`trc --untrusted` / `pipette`): FFI, process, signal
  and registry natives denied, network allowlisted, filesystem confined, and
  step, memory, depth, output and wall-clock budgets enforced.
- Language server (`trc lsp`), `trc fmt` and `trc lint`, and JSON diagnostics
  (`--diagnostics-format=json`).
- Async support across the analyzer, VM and native backend.
- Standard library expansion across collections, math, JSON, file I/O,
  networking, graphics/audio and ML, with generated coverage inventories.
- `lto` and `pgo` release profiles, plus `musttail` tail-call optimization.

### Changed

- The module-aware analyzer is strict by default; `--compat` keeps the legacy
  permissive behavior for multi-file programs.
- Diagnostics use the canonical `error[E0XXX]` format with source locations
  and suggestions.
- Reachable panics in the compiler pipeline were replaced with errors.

### Fixed

- Native/VM/WASM semantic gaps found by the conformance suite (null string
  comparisons, `Result` factories, reference display, tuple indexing).
- Index wraps and unchecked operand reads in the VM and native backend.
- Confinement rejects Windows device names and alternate data streams.
