# Changelog

## 2026-11-29 — G1 passed, roadmap phases 2–15, faster CI

- **G1 ("no known P0 defects") passed** on `feat/g1-no-p0-defects`: native hard
  crashes reduced 65 → 0 across fix waves, each with a named regression test in
  `trc/tests/g1_regressions.rs`. Verified: `cargo build --all --jobs 1` pass,
  `cargo clippy --all --jobs 1 -- -D warnings` clean, `cargo test --all --jobs 1`
  **1,806 passed / 0 failed**.
- Phases 2–14 written out and wired in (JIT, OS readiness, WASM extensions,
  verification/fuzz, security, performance, stdlib waves, graphics/audio, ML).
  Stdlib coverage regenerated: 877 modules, 14,431 public APIs.
- Phase 15 reference lists (`docs/collections-{jvm,cpp,python}.json`), the
  generated per-entry inventory (`docs/collection-coverage.json`), worked
  ergonomics example, and beyond-type justifications added; G11 per-entry gate
  enforced by `trc/tests/collection_coverage.rs`. The object-oriented list uses
  the brand-neutral `jvm` label in its filename and family identifier.
- 18 more pure-`.tr` collection types added under `lib/tt/datastruct/`
  (persistent set/queue/vector/stack, arena list/set/queue, capability
  list/map/set, deterministic map/ordered multiset/sorted multimap/concurrent
  set, binary heap/min-max heap/sparse array/interval map), each with self-tests,
  all 18 aggregators registered in `trc/tests/stdlib_extended_test.rs`.
- `CollectionHelpers.tr` adds the six one-expression ergonomic helpers from
  ROADMAP section 21 (frequencies, group-by, top-k, dedupe, merge, windows) with
  a runnable example, and `Vec.reserve`/`shrinkToFit` are now real capacity
  tracking functions with tests instead of no-ops. The verification-enforcement
  CI gate accepts the env-driven job count while still requiring every umbrella
  command.
- Fixed benchmark compilation (`bytecode::execute` now returns `Vec<String>`,
  so the benchmark joins it; timing closures return unit), removed ignored
  `Result`s in benchmark bodies, removed ignored per-package profile sections
  that Cargo warned about, and cleaned unused imports/variables in tests. All
  targets now compile with zero warnings.
- CI wall time reduced without weakening any gate: Linux uses 4 cargo jobs
  (Windows keeps 1 to avoid page-file exhaustion), the ~17-minute report-only
  native parity run moved to the existing nightly workflow and on-demand runs,
  and nightly workflows staggered to avoid runner contention.

Full native stdlib parity (598/598) remains a G2 gate; no parity claim is made.

## V1 (2026-11-25 baseline, superseded by the entry above)

### Repository
- Reorganized layout: tests under `tests/`, diagnostics under `archive/` and `.local/`.
- No files deleted; everything archived.

### Language
- Added pipe operator `|>` (desugars to function call).
- Region blocks are now a distinct AST node; region-allocated values are tracked and cannot escape their region via return.
- String interpolation `${expr}` in string literals (desugars to concatenation).
- First-class range values: `a..b` / `a..=b` evaluate to tuples; `in` operator for membership.
- Slicing: `a[start:stop:step]` for strings and arrays.
- FP: PersistentList, PersistentMap, LazySeq with take/rangeSeq added to util.
- FP: Pipe operator, HOFs (map/filter/reduce) available across collections.
- Zlib/gzip compression now functional (was stubbed).
- OS primitives (pty, termios, fcntl, resource, tty) are platform-limited with documented synthetic implementations.
- TCO: implemented for direct calls in tail position on both the bytecode VM (frame-reusing `TAIL_CALL` opcode) and the LLVM native backend (`tail` call lowering). Virtual/indirect/native calls and returns inside cleanup scopes are excluded.
- Test suite (stdlib_runtest) now runs files in parallel across available cores.
- Native tail calls are now trampolined at IR level for self-recursion, so deep recursion is stack-safe even in unoptimized `--native` builds.
- WASM backend: full language coverage including collections, enums/Result, closures, HOF callbacks, error handling, tuples, OOP, generics, modules, and File/JSON/regex/OS host bindings.

### Standard library
- DES crypt, bcrypt crypt, and FTP active mode are fully implemented as VM natives with native-backend bridges.
- Fixed reproduced correctness bugs across math/science (17), crypto/encoding (13), networking/serialization (22), collections (12), and string/I/O/regex (12).
- All six HMAC variants are RFC-correct for arbitrary byte keys and messages.
- Large-domain math functions (`tanh`, `asinh`, `acosh`, `erfc`) no longer overflow or cancel incorrectly.

### Verification
- Verified baseline (2026-11-25): `cargo build --all --jobs 1`, `cargo test --all --jobs 1` (1,527 passed, 0 failed across all binaries), and `cargo clippy --all --jobs 1 -- -D warnings` pass. Native stdlib parity remains a report-only known gap at 207/598.
- Bytecode/native parity: 123 of 123 sample programs produce byte-identical output.
- WASM tests: 89 passing tests across 16 integration test files; most compare generated output against the bytecode VM, while three use hardcoded expectations where the VM rejects the source construct (string ordering, substring, tuple indexing). Only stdout is compared and the host shim emulates some natives with fixtures.

### Documentation
- Updated README, tests/README, AGENTS.md spec, HANDOFF.
- Added CONTRIBUTING, CODE_OF_CONDUCT, SECURITY, CITATION, issue/PR templates, dependabot, and a trustworthy CI workflow.
- Added a headless demo gallery: generated SVG screenshots of real program output plus a repository stats card, with a `--check` mode enforcing freshness in CI.

### Pending
- Full C++/Python parity (out of scope for the language implementation).
