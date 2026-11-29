# Standard library coverage report

`docs/stdlib-coverage.json` is a generated inventory of public declarations in
`lib/tt/**/*.tr`. It is not a hand-maintained checklist.

## What the report is, and what it is not

The report answers one narrow question: which public `fn`, `class`, `interface`,
and `enum` declarations exist in the standard library source today? Every count
is computed from the files found under `lib/tt` at generation time. No counts
are hardcoded in the generator.

The report does **not** answer whether those declarations are correct, tested,
exposed on all three backends, or equivalent to any external API. It is an
inventory, not proof of parity with the reference lists named in
`ROADMAP.md` section 21. In particular, it makes no claim of Java, Python, or
NumPy parity, and a high API count is not a 100% coverage result. Closing the
gap between this inventory and a reference list remains the work described in
`ROADMAP.md` phases 9–13.

## Regenerating

Run from the workspace root with PowerShell 7 (`pwsh`):

```
pwsh scripts/gen-stdlib-coverage.ps1
```

The script writes `docs/stdlib-coverage.json`. It reads only `lib/tt/**/*.tr`;
it does not run the compiler or any tests. Output is deterministic: given the
same source tree, repeated runs produce byte-identical JSON (files are sorted
with an ordinal comparison, and no timestamp is recorded).

If a new top-level directory is added under `lib/tt`, the script stops with an
error naming that directory. Add it to the domain mapping in the generator
before regenerating; an unmapped directory is never silently dropped.

## Statuses

| Status | Meaning in this report |
|---|---|
| `implemented` | A public `fn`, `class`, `interface`, or `enum` declaration with that name exists in the listed `.tr` file at the listed line. |

That is the only status emitted today. It is a source-presence marker, not a
quality gate. It does not imply:

- a `.tr` test exists for the API;
- a generated doc page exists for it;
- a cross-backend parity test passes;
- a capability tag or benchmark has been added;
- behavior matches a CPython, Java SE, NumPy, or any other reference API.

`partial`, `missing`, and `explicitly-excluded` appear in `ROADMAP.md` section
21 as the reference-list audit vocabulary. They are not produced by this
generator, which only scans declarations. The Phase 15 generator described
below emits them for the Java/C++/Python collection reference lists; adding
them elsewhere still means performing a real comparison, not relabeling the
present inventory.

## Fields

Each API entry carries `name`, `kind`, `module`, `source`, `line`, `status`, and
`referenceList`. The `referenceList` value is the label for the API's domain
from the `ROADMAP.md` section 21 table; it identifies which reference set the
domain is ultimately meant to be compared against. Its presence does not mean
that comparison has been done.

Each domain carries `moduleCount` (number of `.tr` files mapped to it) and
`apiCount` (number of public declarations found in them). Top-level `totals`
repeats the sums.

## Current inventory

Consult `docs/stdlib-coverage.json` for the current per-domain module and API
totals. This guide deliberately does not hardcode a snapshot: the counts change
whenever `.tr` files are added, removed, or edited, and a hand-maintained table
would go stale. Regenerate the JSON with `pwsh scripts/gen-stdlib-coverage.ps1`
rather than editing it by hand. These numbers describe source size only, not
test coverage or reference-list parity.

## Phase 15 collection coverage (G11)

The reference lists for Phase 15 live in `docs/collections-java.json`,
`docs/collections-cpp.json`, and `docs/collections-python.json`. Their
per-entry source-vs-reference inventory is `docs/collection-coverage.json`:
each Java, C++, and Python entry is mapped to a concrete Titrate class file,
with a status of `implemented`, `partial`, `missing`, or
`explicitly-excluded` and a reason for aliases. This is distinct from the
general API inventory above: it compares named reference entries against
`lib/tt` rather than counting every public declaration.

The inventory is generated, never hand-edited, by:

```
pwsh scripts/gen-collection-coverage.ps1
```

It reports source presence only. An `implemented` entry is not evidence of a
passing self-test, bytecode-VM execution, or cross-backend parity.
