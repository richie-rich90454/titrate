# Standard library organization

`lib/tt/` holds 86 top-level directories (including `bundle`, which defines the bundles below). This page is the authoritative
taxonomy: which domain each directory belongs to, how the domains are exposed
as bundles, and the rules for adding new modules. Nothing listed here is
removed or deprecated; organization is additive.

## Domains

| Domain | Bundle | Directories |
|---|---|---|
| Core language and utilities | `tt::bundle::Core` | `lang`, `foundation`, `util`, `operator`, `text`, `textwrap`, `string`, `pprint`, `dataclass`, `contextlib`, `copy`, `assert`, `config`, `argparse`, `i18n`, `docs`, `test`, `tooling`, `profile`, `debug`, `compiler`, `assay`, `binary`, `decimal`, `fractions`, `random`, `uuid` |
| Collections and iteration | `tt::bundle::Collections` | `datastruct`, `heapq`, `bisect`, `itertools`, `functools` |
| Data, text formats and serialization | `tt::bundle::DataFormats` | `data`, `encoding`, `json`, `csv`, `serialization`, `xml`, `html`, `regex` |
| Mathematics and science | `tt::bundle::Science` | `math`, `numeric`, `statistics`, `linalg`, `calculus`, `sigproc`, `physics`, `chem`, `bio`, `geom`, `units`, `materials`, `sim`, `nlp`, `datascience` |
| Finance and trading | `tt::bundle::Finance` | `finance`, `hft` |
| Networking and concurrency | `tt::bundle::Net` | `net`, `async`, `concurrent`, `mail` |
| System and platform | `tt::bundle::System` | `os`, `sys`, `subprocess`, `io`, `file`, `tempfile`, `compression`, `ffi`, `platform`, `db`, `logging`, `secrets`, `security`, `crypto`, `crypto2`, `packaging`, `time` |
| Graphics, audio and UI | `tt::bundle::Media` | `graphics`, `image`, `ui`, `audio` |
| Machine learning | `tt::bundle::Ml` | `ml` |

Every directory appears exactly once. `scripts/gen-stdlib-coverage.ps1` uses
the same eight domains for its counts, so the table above and
`docs/stdlib-coverage.json` stay consistent.

## Bundles

`lib/tt/bundle/*.tr` are facade modules. Importing one pulls in a curated,
verified subset of its domain plus a `modules()` list naming exactly what it
covers and a `run_all_<domain>_bundle_tests()` entry point. A bundle is a
convenience entry point, never a replacement: every underlying module keeps its
own import path and tests.

## Rules for new modules

1. One primary class or concern per file; file name matches the class name.
2. Explicit generic type arguments and explicit return types.
3. Pure `.tr` first. A native is allowed only for a platform primitive that
   `.tr` cannot express, and it must be capability-tagged and documented.
4. A real self-test with `PASS:`/`FAIL:` output and a `run_all_<name>_tests()`
   aggregator. A test that cannot fail is not a test.
5. No top-level name may silently shadow another module's function: the
   compiler now prefers the current module's own generic and non-generic
   functions, but unique names remain the rule when a call comes from `<main>`.
6. A documented `shortcut: <limit>, <upgrade path>` comment is required for any
   implementation with a known limit. Undocumented stubs are defects.
7. New top-level directories must be added to the domain mapping in
   `scripts/gen-stdlib-coverage.ps1`; the generator fails rather than silently
   skipping an unmapped directory.

## Known overlaps

Several pairs intentionally overlap and are kept for source compatibility:
`util` vs `datastruct` (classic containers live in both), `string` vs
`lang/String*`, `algorithms` vs `algo`, `crypto` vs `crypto2`, `math` sub-packages
vs `numeric`. Consolidation happens through the bundles and documentation, not
by deleting modules, because every path is a public import.
