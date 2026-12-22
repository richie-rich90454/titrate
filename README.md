# Titrate: A Systems Programming Language with a Rust Compiler, Bytecode VM, and LLVM Native Backend

[![CI](https://github.com/richie-rich90454/titrate/actions/workflows/ci.yml/badge.svg)](https://github.com/richie-rich90454/titrate/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust 1.99.1](https://img.shields.io/badge/Rust-1.99.1-orange.svg)](https://www.rust-lang.org/)
[![trc 0.3.0-alpha](https://img.shields.io/badge/trc-0.3.0--alpha-green.svg)](trc/Cargo.toml)
[![pipette 0.2.0](https://img.shields.io/badge/pipette-0.2.0-green.svg)](pipette/Cargo.toml)
[![Documentation](https://img.shields.io/badge/docs-online-blueviolet.svg)](https://richie-rich90454.github.io/titrate/)
[![Pull requests welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg)](docs/guide/contributing.md)

**Titrate is a systems programming language with a Rust compiler, a bytecode VM, an LLVM native backend, and a WASM backend. It provides static types, compile-time generics, closures, ownership with region-based allocation, pattern matching, and a large standard library with built-in scientific computing.**

Write one `.tr` source file and run it on the bytecode VM for quick iteration, compile it to a standalone native executable with LLVM for deployment, or lower it to a WebAssembly module for a host application. Static types, monomorphized generics, and explicit ownership give you control over data representation and memory without a tracing garbage collector.

[Read the documentation](https://richie-rich90454.github.io/titrate/) | [Getting started](docs/guide/getting-started.md) | [What is Titrate?](docs/guide/overview.md) | [Demo gallery](docs/guide/gallery.md)

## Hello, Titrate

The complete program, in `hello.tr`:

```titrate
public fn main(): void {
    io::println("Hello, Titrate!");
}
```

Run it on the bytecode VM, or compile a native executable:

```bash
# Bytecode VM (binary is in target/release from the workspace root)
./target/release/trc hello.tr          # Linux and macOS
.\target\release\trc.exe hello.tr      # Windows PowerShell

# Native executable, produced as hello_native (or hello_native.exe)
./target/release/trc hello.tr --native --release
./hello_native                         # Linux and macOS
.\hello_native.exe                     # Windows PowerShell
```

Both paths print `Hello, Titrate!`. See the [demo gallery](docs/guide/gallery.md) for more programs with their output.

## Why Titrate

| Capability | What it gives you | Learn more |
|------------|-------------------|------------|
| Static types and precise primitives | `byte`, `half`, arbitrary-precision `vast`, and 128-bit `quad`; explicit `as` casts and `is` checks | [Type reference](docs/reference/types.md) |
| Compile-time generics | Monomorphized functions and classes, with no boxing or runtime type checks | [Generics guide](docs/guide/generics.md) |
| Ownership and regions | Move semantics, borrowing, and `region` allocation with escape diagnostics and no tracing garbage collector | [Ownership guide](docs/guide/ownership.md) |
| Closures and function types | Capturing closures, `fn(int): int` type annotations, and arrow bodies | [Closures guide](docs/guide/closures.md) |
| Pattern matching and `Result` | Exhaustive `switch` on enum payloads and `Result<T, E>` with `?` propagation | [Pattern matching](docs/guide/pattern-matching.md), [error handling](docs/guide/error-handling.md) |
| Operator overloading | Define `fn operator+` and other operators on your own types | [Operator overloading](docs/guide/operator-overloading.md) |
| Scientific standard library | Linear algebra, N-dimensional arrays, chemistry, signal processing, and machine learning in `tt` | [Scientific computing](docs/guide/scientific-computing.md) |
| Three backends | Bytecode VM, LLVM native executable, and a WASM code generator with parity tests | [Three backends](#three-backends-one-source) |

Titrate also accepts a limited set of C-style declarations and Java-style method signatures as syntax sugar; see the [syntax sugar reference](docs/guide/syntax-sugar.md).

## Quick Start

### Prerequisites

- **Rust 1.99.1** (the version pinned by CI), installed with [rustup](https://rustup.rs)
- **LLVM 23.1** development files, required by the native backend
  - Windows: install LLVM 23.1 into `C:\Program Files\LLVM\` and add it to `PATH`
  - macOS: `brew install llvm@23`
  - Linux: install `llvm-23-dev` and `libclang-23-dev`
- **MSVC Build Tools** on Windows: Visual Studio 2022 with the "Desktop development with C++" workload

See [building Titrate from source](docs/guide/building-from-source.md) for platform-specific setup.

### Build and run

```bash
git clone https://github.com/richie-rich90454/titrate.git
cd titrate
cargo build --release
```

`trc` is the compiler and VM runner; `pipette` is the build tool for multi-file projects:

```bash
# Single file
./target/release/trc examples/hello.tr

# Multi-file project
./target/release/pipette new myproject
cd myproject
../target/release/pipette run
../target/release/pipette build --wasm   # writes build/wasm/<package>.wasm
```

Run `trc --help` for the full flag list. The main modes are `--native`/`--release` (LLVM executable), `--wasm` (writes `<stem>.wasm`), `--emit-ir`, and `--jit`; `--untrusted` restricts capabilities and resource use, and `--target <triple>` builds the freestanding runtime instead of a program. Subcommands are `trc fmt <file>`, `trc lint <file>`, `trc lsp`, `trc dap` (debug adapter), and `trc repl`.

### Run the tests

```bash
cargo test --all --jobs 1                              # full green gate
cargo test -p trc --test native_samples_parity --jobs 1              # 139/139 exit-code + stdout/stderr parity
cargo test -p trc --test wasm_conformance --jobs 1     # WASM backend parity
```

More targets are listed in [testing and continuous integration](docs/guide/contributing.md).

## Three Backends, One Source

The same `.tr` program can be executed or compiled in three ways:

1. **Bytecode VM (default).** `trc hello.tr` runs the program on Titrate's stack-based virtual machine. This is the default path for development and testing.
2. **LLVM native backend.** `trc hello.tr --native --release` emits a standalone executable named after the source stem (`hello_native`), with LLVM optimizations enabled. See the [native build guide](docs/guide/native-build.md).
3. **WASM backend.** The `trc::codegen::wasm::compile_to_wasm` API lowers a typed Titrate program to a `.wasm` binary exporting `main`, `memory`, and `heap_ptr`. Generated modules import runtime facilities from the host, so embedding one requires a small host shim; the supported constructs and current limitations are documented in the [WebAssembly backend guide](docs/guide/wasm-backend.md). `trc hello.tr --wasm` writes `hello.wasm` beside the source.

The bytecode and native paths are compared on the exit code plus normalized stdout and stderr across every eligible sample program (CRLF stripped; backend-specific warning and codegen lines are dropped from stderr); most WASM tests run generated modules on `wasmi` and compare their printed output with the bytecode VM, while a few use hardcoded expectations where the VM rejects the source construct (string ordering, substring, tuple indexing). Only stdout is compared and the host shim emulates some natives with fixtures.

The workspace also ships a JIT tier (`trc --jit`, a default Cargo feature) that runs a supported subset of `main` natively, compiles hot functions in the background, and falls back to the VM with a logged reason, and `titrate_rt`, a `no_std` runtime for freestanding images. `trc --target x86_64-unknown-none` (or `x86_64-unknown-none-elf`) builds that runtime with the shipped linker script; other triples are rejected. The target specification lives at `trc/targets/x86_64-unknown-none.json`.

## Demo Gallery

These terminal captures were generated headlessly from real Titrate programs. Each one links to the curated gallery page, where the exact run command is listed.

| Demo | What it shows |
|------|---------------|
| [![Hello World demo: Titrate source for main() with io::println and its three-line output](docs/assets/demo-hello.svg)](docs/guide/gallery.md) | **Hello World** — entry point, string output, and mutable `var` declarations. Run `trc examples/hello.tr`. |
| [![Fibonacci demo: iterative and recursive fib() implementations with their printed sequence](docs/assets/demo-fibonacci.svg)](docs/guide/gallery.md) | **Fibonacci** — recursion, iteration, `while` loops, and function return types. Run `trc examples/fibonacci.tr`. |
| [![Collatz sequence demo: source computing steps and max value with its wrapped sequence output](docs/assets/demo-collatz.svg)](docs/guide/gallery.md) | **Collatz sequence** — `ArrayList`, conditionals, and a `while` loop that tracks a running maximum. Run `trc demos/collatz.tr`. |
| [![Caesar cipher demo: source encrypting and decrypting text with printed original, encrypted, and decrypted lines](docs/assets/demo-caesar-cipher.svg)](docs/guide/gallery.md) | **Caesar cipher** — string indexing, character ranges, and modular arithmetic. Run `trc demos/caesar_cipher.tr`. |
| [![CSV to JSON demo: source splitting CSV rows and the JSON array it prints](docs/assets/demo-csv-to-json.svg)](docs/guide/gallery.md) | **CSV to JSON** — file reads, `String.split`, and formatted output. Run `trc demos/csv_to_json.tr <file.csv>`. |
| [![Project stats graphic: versions, test suites, and parity counts for Titrate](docs/assets/site-stats.svg)](docs/guide/gallery.md) | **Project at a glance** — toolchain versions, test suites, and verified parity counts. |

Browse all six in the [demo gallery](docs/guide/gallery.md), or see the full [list of shipped demos](docs/guide/demos.md).

## Project Status

The language is functional and under active development. `trc` is at version `0.3.0-alpha` and `pipette` is at `0.2.0`.

- **Verified baseline (2026-12-20, `main`, Windows CI run):** `cargo build --all` pass, `TITRATE_STDLIB_SHARD=skip cargo test --all` (**2,072 passed, 0 failed** across all binaries; the stdlib shards run separately), and `cargo clippy --all -- -D warnings` clean. The G1 pass ("no known P0 defects", native hard crashes 65 → 0, each fixed with a named regression test) is recorded in [HANDOFF.md](HANDOFF.md) §10. Full native stdlib parity across the 658-file corpus is a G2 gate and is not claimed here.
- **Native parity:** **139 of 139** eligible programs in `examples/` and `demos/` pass exit-code and normalized stdout/stderr bytecode/native parity in `cargo test --all`.
- **WASM tests:** the WebAssembly suite spans **17** integration test files; most compare generated modules against the bytecode VM on the supported feature set, while a few use hardcoded expectations where the VM rejects the source construct (string ordering, substring, tuple indexing). Only stdout is compared and the host shim emulates some natives with fixtures.

For a historical inventory of implemented modules, native functions, and tests, see the [archived capability summary](docs/SUMMARY.md). For release notes, see the [change log](docs/CHANGELOG.md). Documentation in this repository describes `trc` 0.3.0-alpha.

## Documentation

- [What is Titrate?](docs/guide/overview.md) — language overview, use cases, and frequently asked questions
- [Getting started](docs/guide/getting-started.md) — installation and the first program
- [Demo gallery](docs/guide/gallery.md) — six runnable examples with generated screenshots
- [Building from source](docs/guide/building-from-source.md) — prerequisites and build commands for each platform
- [Language guide](docs/guide/variables.md) — variables, functions, classes, enums, and control flow
- [Ownership and regions](docs/guide/ownership.md) — memory safety model
- [LLVM native backend](docs/guide/native-intro.md) — native compilation and C interoperability
- [WebAssembly backend](docs/guide/wasm-backend.md) — supported constructs, host imports, and limitations
- [Standard library reference](docs/guide/stdlib.md) — modules shipped with Titrate
- [Frequently asked questions](docs/guide/faq.md) — common questions and troubleshooting

The same material is published at the [Titrate documentation site](https://richie-rich90454.github.io/titrate/).

## Contributing

Contributions to the compiler, virtual machine, standard library, documentation, and examples are welcome. Start with the [contributing guide](docs/guide/contributing.md), then open an issue or a pull request on [GitHub](https://github.com/richie-rich90454/titrate). Bug reports with a small `.tr` reproduction are especially useful.

## License

Titrate is released under the [Apache License 2.0](LICENSE).
