# Stability and versioning

This page is the compatibility contract for Titrate. It covers what counts as
public surface, how versions are assigned, how deprecations are announced, and
what must be true before a 1.0 release.

The project is at `0.x` today (`trc` 0.3.0-alpha). Pre-1.0 releases may still
change the surface described below, but only through the deprecation process
here, never silently.

## Versioning

Titrate follows [Semantic Versioning](https://semver.org/) with one version for
the whole distribution: the language, the standard library, the `trc` command
line tool, and the `pipette` build tool.

| Change | Pre-1.0 (`0.y.z`) | Post-1.0 (`x.y.z`) |
|---|---|---|
| Removal or incompatible change of stable surface | minor bump (`y`) | major bump (`x`) |
| New feature, new stdlib API, new CLI flag | minor bump (`y`) | minor bump (`y`) |
| Bug fix, diagnostic wording, performance | patch bump (`z`) | patch bump (`z`) |

- The `0.y` series is the development line; a `0.y` release may deprecate
  surface that is removed in the next `0.(y+1)` release.
- `1.0.0` freezes the stable surface in this document: code that compiles and
  runs against `1.0` keeps compiling and running on every `1.x` release.
- Internal crates (`titrate_rt`, `titrate_native`) are versioned with the
  distribution and carry no separate compatibility promise.

### What counts as public surface

| Surface | Examples |
|---|---|
| Language | Syntax, type system rules, semantics of programs that pass the analyzer |
| Standard library | Public modules, types, functions in `lib/tt/` |
| CLI | `trc` flags, `pipette` subcommands, exit codes |
| Stable diagnostics | The `error[E0XXX]` codes; message text may change |
| Manifest | `Titrate.toml` fields |

Not covered: internal Rust APIs of the `trc` crate, generated native headers,
`--compat` mode, `--untrusted` limits that only tighten, VM bytecode layout,
JSON diagnostic field additions, and anything documented as unstable.

## Stability tiers

| Tier | Meaning | Change rules |
|---|---|---|
| Stable | Default language, stdlib, CLI surface | Deprecation process below |
| Unstable | Marked experimental in the guide or behind a flag | May change in any release |
| Internal | Implementation details, `trc` Rust APIs, bytecode | No promise |

## Deprecation policy

1. **Announce.** A deprecation is recorded in `CHANGELOG.md` under
   `Deprecated` and in the reference documentation for the item.
2. **Warn.** Where a diagnostic can see the use, the compiler emits a
   `deprecated:` warning that names the replacement.
3. **Wait.** A deprecated item stays functional for at least one minor release
   before removal (pre-1.0: at least one `0.y` release; post-1.0: until the next
   minor release at the earliest).
4. **Remove.** Removal happens only in a release that is allowed to break the
   surface (a minor pre-1.0, a major post-1.0) and is listed under `Removed`.

Security fixes may bypass this process when leaving an item in place would
keep a vulnerability reachable; the changelog then says so explicitly.

## 1.0 checklist

The 1.0 milestone is reached when every gate in `ROADMAP.md` §23 is satisfied
and the release-engineering items below are done.

### Roadmap gates (ROADMAP §23)

| Gate | Condition | 1.0 requirement |
|---|---|---|
| G0 | Baseline recorded | Reproducible baseline of build, test and benchmark results is checked in |
| G1 | No known P0 defects | No open P0 issue |
| G2 | VM≡native≡WASM≡oracle bytes on the full corpus, including stdlib | Parity suite green on the release tag |
| G3 | Untrusted isolation enforced; fuzz clean | Isolation tests and a fuzz run with no findings |
| G4 | VM performance targets met | Published numbers against the targets |
| G5 | Native performance targets met; Rust comparison published | Published numbers against the targets |
| G7 | Stdlib coverage 100% | Every entry in the coverage inventory implemented or documented as excluded |
| G8 | Graphics/audio cross-platform | Verified on the supported platforms |
| G9 | ML benchmarks pass | Benchmarks green |
| G10 | QEMU kernel boot | `qemu-system-x86_64 -kernel <elf>` boots the freestanding image |
| G11 | Phase 15 coverage complete; "no issues" gate passed; exclusions documented | Exit contract reviewed and signed off |

Maturity levels `L0`–`L7` in the same section map onto these gates; 1.0 means
the gates are met, not merely that the version number changed.

### Release engineering

- [ ] Stable surface listed and reviewed in this document
- [ ] Deprecation process exercised at least once
- [ ] `CHANGELOG.md` up to date and human-reviewed for every release
- [ ] Reproducible builds: two builds of a tag produce byte-identical artifacts
- [ ] Release artifacts signed (sigstore/cosign) and signatures verified in CI
- [ ] `SHA256SUMS` published with every release
- [ ] Supported platform matrix stated and tested
- [ ] Upgrade guide from the last pre-1.0 release published
- [ ] Security policy and private disclosure channel published
- [ ] 1.0 release notes approved by the maintainers

## Toward 1.0

Current gate status, derived from the repository on 2026-12-22. "Verified"
means the evidence exists in the tree; "Unverified" means no recorded run or
artifact proves it, even if the work may be partly done. Counts are
source-derived and were not re-run in this pass.

| Gate | Evidence in the repository | Status |
|---|---|---|
| G0 Baseline recorded | `HANDOFF.md` §0 records the 2026-12-20 Windows CI run (`.local/job_win_v_final2.log`: 87 suites, 2,072 passed, 0 failed) | Verified |
| G1 No known P0 defects | `HANDOFF.md` §10 (passed 2026-11-28); named regression tests in `trc/tests/g1_regressions.rs` | Verified (date-stamped) |
| G2 VM≡native≡WASM on the full corpus | `native_samples_parity` 139/139 recorded; full stdlib native parity not re-run since the corpus grew to 658 files | Unverified |
| G3 Untrusted isolation; fuzz clean | `trc/src/runtime_policy.rs` and isolation tests exist; no external security review or clean fuzz campaign is recorded | Partial |
| G4 VM performance targets | No published criterion benchmark table | Unverified |
| G5 Native performance + Rust comparison | No published benchmark comparison | Unverified |
| G7 Stdlib coverage 100% | `docs/stdlib-coverage.json` (1,148 modules, 17,521 APIs) is source-presence only; reference lists are Java 287/288, CPython 178/183, NumPy 112/112 | Not met |
| G8 Graphics/audio cross-platform | Win32 window and `winmm` audio backends on Windows; Linux cross-platform open | Partial |
| G9 ML benchmarks pass | `docs/sklearn-coverage.json`: 7 implemented / 24 partial / 5 missing; no ML benchmark result recorded | Unverified |
| G10 QEMU kernel boot | `trc/targets/x86_64-unknown-none.json` and `titrate_rt` exist; no recorded QEMU boot | Unverified |
| G11 Phase 15 coverage; exclusions documented | Phase 15 types landed and the G1 sub-gate passed; reference-list coverage incomplete and exclusions not finalized | Not met |

G6 is reserved and has no condition.

## Related documents

- `CHANGELOG.md` - what changed in each release
- `docs/guide/release-profiles.md` - reproducible-ish `lto`/`pgo` release builds
- `ROADMAP.md` §23 - gates and maturity levels
