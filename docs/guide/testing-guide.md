# Testing the Standard Library

Standard library tests are written in Titrate, next to the code they exercise, and then discovered by Rust harnesses that compile and run them through the bytecode VM. There are two layers: the self-tests inside each module, and the harness entry points that register those self-tests.

## Self-tests live with the module

Each stdlib module ends with a `// ==================== tests ====================` section containing `public fn test_*(): void` functions that print `PASS:` or `FAIL:` lines, plus one aggregator named `run_all_<module>_tests()`.

This is the complete test section of `lib/tt/datastruct/Vector.tr`:

```titrate
// ==================== tests ====================

public fn test_vec_add_capacity(): void {
    let v: Vector<int> = new Vector<int>(2);
    let initialCapacity: int = v.capacity();
    v.add(10);
    v.add(20);
    v.add(30);
    if (initialCapacity == 2 && v.capacity() == 4 && v.size() == 3
            && v.get(0) == 10 && v.get(1) == 20 && v.get(2) == 30) {
        io::println("PASS: vec add/capacity");
    } else {
        io::println("FAIL: vec add/capacity");
    }
}

public fn test_vec_set_insert(): void {
    let v: Vector<string> = new Vector<string>(4);
    v.add("b");
    v.add("c");
    v.insertElementAt("a", 0);
    v.set(2, "C");
    if (v.size() == 3 && v.capacity() == 4
            && v.get(0) == "a" && v.get(1) == "b" && v.get(2) == "C") {
        io::println("PASS: vec set/insertElementAt");
    } else {
        io::println("FAIL: vec set/insertElementAt");
    }
}

public fn test_vec_remove_clear(): void {
    let v: Vector<int> = new Vector<int>(2);
    v.add(1);
    v.add(2);
    v.add(3);
    v.remove(1);
    let sizeAfterRemove: int = v.size();
    let firstAfterRemove: int = v.get(0);
    let secondAfterRemove: int = v.get(1);
    let capAfterRemove: int = v.capacity();
    v.clear();
    if (sizeAfterRemove == 2 && firstAfterRemove == 1 && secondAfterRemove == 3
            && capAfterRemove == 4 && v.capacity() == 4
            && v.size() == 0) {
        io::println("PASS: vec remove/clear");
    } else {
        io::println("FAIL: vec remove/clear");
    }
}

public fn run_all_vector_tests(): void {
    io::println("=== datastruct/Vector.tr Tests ===");
    test_vec_add_capacity();
    test_vec_set_insert();
    test_vec_remove_clear();
}
```

The contract the harness relies on:

- Test functions are `public`, take no parameters, and return `void`.
- Failures are reported by printing a line containing `FAIL:`.
- Success is reported by printing `PASS:` (or `PASS ...`).
- The aggregator is `public fn run_all_*_tests(): void` and calls every test in the file.

## Registering a module

### Thin wrapper files

`tests/stdlib/src/tests/<domain>/test_<module>.tr` files are harness wrappers. They import the stdlib module and delegate to its aggregator; they do not duplicate test bodies. From `tests/stdlib/src/tests/util/test_stdlib_aggregators.tr`:

```titrate
// Thin harness wrappers for lib/tt util aggregators.
// Each wrapper delegates to the self-contained run_all_*_tests() declared in
// the corresponding stdlib module; no test bodies are duplicated here.
import tt::util::Pair;
import tt::util::Range;
import tt::util::Lazy;

public fn run_all_pair_stdlib_tests(): void { Pair.run_all_pair_tests(); }
public fn run_all_range_stdlib_tests(): void { Range.run_all_range_tests(); }
public fn run_all_lazy_stdlib_tests(): void { Lazy.run_all_lazy_tests(); }
```

A wrapper file can also contain the `run_all_*_tests()` aggregator itself, or plain `public fn test_*()` functions; the harness accepts either shape.

### Discovery by `stdlib_runtest_all`

`trc/tests/stdlib_runtest.rs` is the corpus harness. For each `.tr` file under `tests/stdlib/src/tests` (`TESTS_DIR`):

1. The source is read.
2. If the file has no `main`, a synthetic `public fn main(): void` is injected. It calls every `run_all_*_tests()` name found by a regex; if none exist, it calls every `public fn test_*()` with no parameters. A file with neither is rejected rather than run with an empty main.
3. The file is compiled with `compile_with_modules` using the workspace root as `PROJECT_ROOT`, so `import tt::lang::String;` resolves to `lib/tt/lang/String.tr`.
4. It runs in a fresh bytecode VM with an isolated sandbox copy of the fixtures.
5. The file passes only when the output contains no `FAIL:` line and emits at least one `PASS` marker (files that define their own `main` are checked by their own output contract).

Each file runs in a worker thread with a 30 second timeout (`PER_FILE_TIMEOUT_SECS`). Workers default to the available parallelism capped at 8, and can be overridden with `TITRATE_STDLIB_WORKERS`. The corpus can be sharded with `TITRATE_STDLIB_SHARD` (`index/count`, or `skip`). The harness asserts that at least 581 test files were found.

### Direct aggregator coverage

`trc/tests/stdlib_extended_test.rs` contains `test_stdlib_expansion_aggregators`, which imports stdlib modules and calls their `run_all_*_tests()` aggregators directly in one VM pass. Its comment describes it as the bytecode VM counterpart to the per-file wrappers used by `stdlib_runtest_all`.

### Ad-hoc files

`trc/tests/batch_runtest.rs` runs an explicit list of `.tr` files from the `TR_FILES` environment variable using the same synthetic-main discovery and VM execution. It is useful for running one module's self-tests without the whole corpus.

### Conformance suite

`tests/stdlib/src/tests/conformance/` holds cross-cutting `.tr` programs (casts, collections, control flow, errors, functions, generics, literals, OO, operators, optional, ownership, strings, tuples) that encode the language rules in `AGENTS.md`. They are discovered by `stdlib_runtest_all` like any other test file, so a regression in a core rule fails the stdlib harness rather than only a Rust unit test.

## Running

```bash
cargo test --test stdlib_runtest   # full .tr corpus harness
cargo test --test batch_runtest    # ad-hoc files via TR_FILES
cargo test --test stdlib_test      # native-level stdlib integration tests
```

Use `AGENTS.md` for the current canonical test commands.

## Fuzz and property harnesses

`trc/tests/fuzz_*.rs` are deterministic fuzz harnesses and `trc/tests/property_*.rs` are property tests. Both drive fixed-seed generators (a small LCG, standard library only), so a failure is reproducible from the iteration number alone. They run in a worker thread with a timeout: a structured `Err` from the code under test is acceptable, a panic or a hang is a failure.

| Target | What it checks |
|--------|----------------|
| `fuzz_analyzer` | The analyzer never panics or hangs on token-mutated programs. |
| `fuzz_differential` | The bytecode VM, WebAssembly host and interpreter agree on generated programs. |
| `fuzz_expressions` | Random expression ASTs compile and run without panicking. |
| `fuzz_lsp_json` | The LSP JSON parser/writer and `Content-Length` framing reject malformed input without panicking. |
| `fuzz_modules` | Generated import graphs (cyclic and missing included) compile or fail with structured errors. |
| `fuzz_natives` | Native calls with wrong-typed arguments return structured results or errors. |
| `fuzz_tir_lowering` | TIR lowering never panics or hangs. |
| `property_bytecode_vm` | A program the bytecode compiler accepts runs or returns a VM error, never panics. |
| `property_tir_lowering` | Any successful `tir::lower` output passes `TirProgram::validate`. |
| `property_lsp_position` | LSP UTF-16 positions round-trip through the public `references`/`document_symbols` surface, including non-BMP characters. |

`scripts/verify-fuzz.ps1` is the gate. It discovers every `trc/tests/fuzz_*.rs` file automatically, runs each with `cargo test -p trc --test <name>`, then runs the `trc-fuzz` binary cases, and writes `target/verification/fuzz-summary.json`. Adding a new `fuzz_*.rs` harness is enough for it to be gated; the script needs no edit. It takes `-Iterations` and `-Seed` for the `trc-fuzz` cases, and `-OutFile` to relocate the summary.
