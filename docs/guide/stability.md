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

## Related documents

- `CHANGELOG.md` - what changed in each release
- `docs/guide/release-profiles.md` - reproducible-ish `lto`/`pgo` release builds
- `ROADMAP.md` §23 - gates and maturity levels
