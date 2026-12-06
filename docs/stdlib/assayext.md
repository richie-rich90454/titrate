# AssayExt

Extended testing support: fixtures with setup/teardown, suites with skip and
expected-failure handling, parameterized tests, and micro-benchmarks. It builds
on the base `Assay` framework.

```titrate
import tt::lang::AssayExt;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `TestFixture` | `init` | `init()` | Empty fixture |
| `TestFixture` | `setup` | `setup(f: fn(): void): void` | Run before each test |
| `TestFixture` | `teardown` | `teardown(f: fn(): void): void` | Run after each test |
| `TestFixture` | `test` | `test(name: string, f: fn(): void): void` | Register a named test |
| `TestSuite` | `init` | `init()` | Empty suite |
| `TestSuite` | `addFixture` | `addFixture(fixture: TestFixture): void` | Add a fixture |
| `TestSuite` | `skipTest` | `skipTest(name: string): void` | Skip a test by name |
| `TestSuite` | `expectFailure` | `expectFailure(name: string): void` | Mark a test as expected to fail |
| `TestSuite` | `run` | `run(): HashMap<string, ArrayList<HashMap>>` | Execute and bucket results |
| `BenchmarkResult` | `init` | `init(min: long, max: long, mean: double, median: double, total: long, iters: int)` | Timing statistics |
| `BenchmarkResult` | `toString` | `toString(): string` | Human-readable summary |
| top-level | `parameterizedTest` | `parameterizedTest(params: ArrayList<Variant>, f: fn(Variant): void): ArrayList<fn(): void>` | Expand one test over parameters |
| top-level | `benchmark` | `benchmark(f: fn(): void, iterations: int): BenchmarkResult` | Time a function repeatedly |

## Example

```titrate
import tt::lang::AssayExt;

let fixture = new TestFixture();
fixture.setup(fn(): void { io::println("setup"); });
fixture.teardown(fn(): void { io::println("teardown"); });
fixture.test("addition works", fn(): void {
    if (1 + 1 != 2) { throw "bad arithmetic"; }
});

let suite = new TestSuite();
suite.addFixture(fixture);
suite.skipTest("addition works");
let results = suite.run();
io::println(Integer.toString(results.get("skipped").size()));  // 1

let bench = benchmark(fn(): void { let x = 1 + 1; }, 100);
io::println(bench.toString());
```

## Notes

- `run` returns a map with keys `"passed"`, `"failed"`, `"skipped"`, and
  `"unexpected_pass"`, each holding a list of result maps (`name`, `status`,
  and optionally `error` or `note`).
- A test that throws when marked `expectFailure` is counted as passed with
  `note = "expected_failure"`; if it succeeds it lands in `"unexpected_pass"`.
- Teardown errors are swallowed and do not change a test's result.
- `benchmark` times each iteration with a monotonic clock and reports
  nanosecond statistics; `iterations` must be at least 1.
