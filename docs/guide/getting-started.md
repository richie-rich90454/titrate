---
description: Install the Titrate systems programming language with its Rust compiler, bytecode VM, and LLVM native backend, then write and run your first .tr program.
---

# Getting Started with Titrate: Installation and Your First Program

Welcome to Titrate! If you have ever wished for a language that combines the safety of strong types and ownership with the expressiveness of pattern matching and algebraic data types — you are in the right place. Titrate is designed to give you confidence in your code: the compiler catches whole classes of bugs before your program ever runs, while keeping the syntax clean and approachable.

Whether you are coming from C++, Python, Rust, or somewhere else entirely, this guide will walk you through everything you need to get up and running. If you want to see the language in action first, browse the [demo gallery](./gallery). Let us dive in!

## Choose Your Path

**Two paths are available depending on your setup:**

- **Fast Path (2-3 minutes)** — If you already have Rust, LLVM, and Git installed, skip to [Fast Path for Experienced Developers](#fast-path-for-experienced-developers).
- **Complete Installation (15-30 minutes)** — If you are setting up from scratch, follow the [Complete Installation for Newcomers](#complete-installation-for-newcomers) section below.

## Fast Path for Experienced Developers

If you have Rust 1.99.1+, LLVM development files (23.1), and Git installed, you can build and run your first program in 2-3 minutes:

```bash
# Clone and build (1-2 minutes)
git clone https://github.com/richie-rich90454/titrate.git
cd titrate
cargo build --release

# Create and run your first program (1 minute)
echo 'public fn main(): void { io::println("Hello, Titrate!"); }' > hello.tr
trc hello.tr
```

Expected output: `Hello, Titrate!`

**Time estimate:** 2-3 minutes total. The release build takes 1-2 minutes. Creating and running hello.tr takes under 1 minute.

::: tip Already have a pre-built binary?
If you have access to a pre-built `trc` binary, you can skip the build step entirely and run hello.tr in under 1 minute.
:::

Skip to [Your First Program](#your-first-program) for a detailed walkthrough.

## Complete Installation for Newcomers

If you are starting from scratch, follow these steps to install all prerequisites and build the compiler.

### Prerequisites

Before building Titrate, ensure you have these tools installed:

1. **Rust and Cargo** — Install Rust 1.99.1 or later from [rustup.rs](https://rustup.rs/). Run `rustc --version` to verify.

2. **LLVM development files** — Required for the native backend. Install via your system package manager:
   - Ubuntu/Debian: `sudo apt install llvm-23-dev libclang-23-dev`
   - macOS: `brew install llvm@23`
   - Windows: Install LLVM 23.1 from [llvm.org](https://llvm.org/) or use the Visual Studio installer

3. **Git** — Clone the repository with `git clone https://github.com/richie-rich90454/titrate.git`.

::: warning Windows Users
LLVM installation on Windows requires downloading the LLVM installer from llvm.org or using the Visual Studio installer. Ensure you select the "LLVM development tools" option during installation.
:::

### Build Steps

1. **Clone the repository:**

```bash
git clone https://github.com/richie-rich90454/titrate.git
cd titrate
```

**Time:** 1-3 minutes depending on network speed.

2. **Build the compiler in release mode:**

```bash
cargo build --release
```

**Time:** 5-10 minutes on first build. The release build compiles all compiler components with optimizations.

The compiler binary `trc` is created in `target/release/`. You can add it to your PATH:

```bash
# Linux/macOS
export PATH="$PWD/target/release:$PATH"

# Windows PowerShell
$env:Path += ";$PWD\target\release"
```

3. **Verify the build:**

```bash
trc --help
```

You should see the usage text and the compiler version on the first line.

**Total time for complete installation:** 15-30 minutes depending on your system and network speed.

## Your First Program

There is no better way to learn a language than writing code. Let us create the classic "Hello, World!" program — and walk through every piece of it.

Create a file called `hello.tr` and add the following:

```titrate
public fn main(): void {
    io::println("Hello, Titrate!");
}
```

Let us break this down line by line:

- **`public fn main(): void`** — This declares the entry point of your program. Every Titrate program starts executing from `main()`. The `: void` part tells the compiler this function does not return a value.
- **`io::println(...)`** — This calls the `println` function from the `io` module. Both `::` and `.` can be used to call module-level functions (`io::println(...)` or `io.println(...)`); `::` is shown here for clarity.
- **`"Hello, Titrate!"`** — a string literal. Titrate uses `string` (lowercase) as the type name.

## Running a Program

Save your file and run it with the compiler:

```bash
trc hello.tr
```

You should see `Hello, Titrate!` printed to your terminal. Congratulations — you have just written and run your first Titrate program!

::: tip Try It Yourself
Before moving on, try modifying the program to get comfortable:
- Change the message to print your name instead.
- Add a second `io::println` call on the next line to print something else.
- Try printing a number: `io::println(Integer.toString(42));`
:::

## Interactive REPL

For quick experiments you can evaluate Titrate code interactively instead of
writing a file:

```bash
trc repl
```

Each line is evaluated in a session that remembers what you defined before, so
functions, classes and variables from earlier lines stay available:

```
tr> let x = 40;
tr> x + 2
42
tr> fn double(v: int): int { return v * 2; }
tr> double(x)
80
```

A bare expression prints its value; statements run silently. Unclosed braces,
parentheses or brackets continue the entry on the next line. Errors are printed
and the session keeps going. Commands start with `:`:

| Command | Effect |
|---------|--------|
| `:help` | Show the command list |
| `:quit`, `:q` | Leave the REPL |
| `:clear` | Forget all definitions and start fresh |
| `:load <file>` | Run a `.tr` file into the session |

The prompt is only printed when stdin is a terminal, so you can also pipe input:

```bash
echo "1 + 2" | trc repl
```

::: note
The REPL replays the accepted history on every line to rebuild state. Side
effects such as file writes, `io::readLine` or randomness run again on each
replay, and functions cannot close over variables defined at the prompt.
:::

## Editor and Debugger Tools

`trc` also speaks the protocols editors expect:

- `trc lsp` runs the language server: diagnostics, hover, completion,
  go-to-definition, document symbols, references, rename (with prepare-rename),
  code actions, and inlay hints.
- `trc dap` runs a Debug Adapter Protocol server over stdio, so an editor can
  set breakpoints, step, and inspect a running program.
- `trc fmt <file>` formats source (add `--write` to rewrite in place), and
  `trc lint <file>` prints advisory warnings.

## Using Pipette

Titrate ships with **pipette**, a build tool and package manager. For projects larger than a single file, pipette manages compilation, dependencies, and execution.

```bash
pipette new myproject    # create a new project
pipette build            # compile to bytecode
pipette build --wasm     # compile to build/wasm/<package>.wasm
pipette run              # build and run
pipette lock             # write Titrate.lock (--check verifies without writing)
pipette sbom             # emit a CycloneDX SBOM from the lockfile
```

When you run `pipette new myproject`, it creates a project directory with a standard layout, including a configuration file and a `src/` directory for your code. This is the recommended way to structure anything beyond a quick script.

See [Build Tool](./build-tool) for the full pipette guide.

## What You Will Learn

By the end of this guide, you will be comfortable with the core building blocks of Titrate:

- **Variables** — How to declare immutable, mutable, and compile-time constant values
- **Functions** — Defining and calling functions, including generic functions
- **Classes** — Object-oriented programming, constructors, and interfaces
- **Enums** — Algebraic data types that model your domain precisely
- **Pattern Matching** — Exhaustive, type-safe branching on enum values
- **Ownership** — Memory safety without garbage collection
- **Generics** — Writing code that works across types
- **Modules** — Organizing multi-file projects with imports

## What is Next?

After running your first program, continue learning Titrate with these guides. Each section builds on the previous one, taking you from basic syntax to advanced systems programming. For a high-level introduction to the language and its design, start with [what Titrate is](./overview).

### Progressive Learning Path

Titrate's learning curve progresses through three distinct phases. Each phase introduces new concepts while reinforcing previous skills.

```
┌─────────────────────────────────────────────────────────────────────────────┐
│                              PHASE 1: BASICS                                │
│                                                                             │
│   Variables ──▶ Functions ──▶ Control Flow ──▶ Strings & Literals          │
│   (let/var)     (fn name)      (if/while/for)   (raw strings)               │
│                                                                             │
│   Skills: Declare values, define logic, branch and loop                    │
│   Time: 1-2 days                                                           │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│                           PHASE 2: INTERMEDIATE                            │
│                                                                             │
│   Classes ──▶ Interfaces ──▶ Enums ──▶ Generics ──▶ Error Handling         │
│   (fn init)   (implements)   (ADTs)    (<T>)        (Result<T,E>)           │
│                                                                             │
│   Skills: Structure data, enforce contracts, handle failures explicitly    │
│   Time: 3-5 days                                                           │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│                            PHASE 3: ADVANCED                                │
│                                                                             │
│   Pattern    ──▶ Closures ──▶ Operator ──▶ Iterators ──▶ Ownership         │
│   Matching      (fn()=>)     Overloading  (for-in)      (Owned<T>)          │
│                                                                             │
│   Skills: Match patterns, capture closures, overload operators, iterate    │
│   Time: 1-2 weeks                                                          │
└─────────────────────────────────────────────────────────────────────────────┘
                                    │
                                    ▼
┌─────────────────────────────────────────────────────────────────────────────┐
│                          PHASE 4: SPECIALIZATION                           │
│                                                                             │
│   Modules ──▶ Native Backend ─▶ Domain-Specific Libraries                 │
│   (import)    (--native)        (bio/ml/physics/hft)                        │
│                                                                             │
│   Skills: Organize projects, compile to native, use domain libraries       │
│   Time: ongoing                                                            │
└─────────────────────────────────────────────────────────────────────────────┘
```

### Recommended Learning Sequence

Follow this sequence to build a solid foundation:

**Phase 1 — Basics (1-2 days):**

1. **[Variables](./variables)** — Learn `let`, `var` and `const` declarations with type inference. Understand how Titrate infers types and when to specify them explicitly.

2. **[Functions](./functions)** — Define functions with `name: Type` parameters, write generic functions and understand recursion. Master the canonical `fn` syntax.

3. **[Control Flow](./control-flow)** — Master `if`/`else`, `while`, `for` loops and `break`/`continue` for fine-grained control. Learn how Titrate's control flow differs from C and Python.

4. **[Strings & Literals](./raw-strings)** — Understand string escapes, raw strings, numeric literals and character literals. Learn how to write clean string constants.

**Phase 2 — Intermediate (3-5 days):**

5. **[Classes](./classes)** — Create classes with fields and methods, use constructors with `fn init()`, and understand the difference between Titrate and C++ class syntax.

6. **[Interfaces](./interfaces)** — Define contracts with interface methods, implement multiple interfaces and write polymorphic code.

7. **[Enums](./enums)** — Model domain data with algebraic data types, use enum variants with payloads and understand pattern matching.

8. **[Generics](./generics)** — Write type-safe reusable code with zero runtime overhead through [monomorphization](./glossary#monomorphization). Learn when generics beat `Variant`.

9. **[Error Handling](./error-handling)** — Handle failures explicitly with `Result<T, E>` and the `?` propagation operator. Understand why Titrate avoids exceptions.

**Phase 3 — Advanced (1-2 weeks):**

10. **[Pattern Matching](./pattern-matching)** — Match on enum variants, extract payload data and write exhaustive `switch` statements. Learn how pattern matching catches bugs at compile time.

11. **[Closures](./closures)** — Write anonymous functions with `fn(x): T => expr`, capture variables by reference and pass functions as arguments.

12. **[Operator Overloading](./operator-overloading)** — Define natural syntax for your types with `fn operator+`, `fn operator*` and more. Build expressive DSLs for math and physics.

13. **[Iterators](./iterators)** — Implement `Iterable<T>` and `Iterator<T>`, use custom iterators in `for-in` loops and chain iterator operations.

14. **[Ownership](./ownership)** — Understand memory safety without garbage collection using `Owned<T>` ([glossary](./glossary#owned)), borrows and `regions` ([glossary](./glossary#region)). Learn how ownership differs from Rust.

**Phase 4 — Specialization (ongoing):**

15. **[Modules](./modules)** — Organize code across files, use `import` with `::` syntax and control visibility with `public`/`private`. Build multi-file projects.

16. **[Native Backend](./native-intro)** — Compile to standalone executables with LLVM. Learn when to use bytecode vs. native compilation. The [WASM backend](./wasm-backend) is a third option, reached through `trc --wasm` or the library API.

17. **Domain-Specific Guides** — Apply Titrate to your field:
    - [Scientific Computing](./scientific-computing) — Math, statistics, linear algebra
    - [Bioinformatics](./bio-guide) — Sequence analysis, alignments, phylogenetics
    - [Physics Simulation](./physics-guide) — Particle systems, force fields, rigid bodies
    - [Machine Learning](./ml-guide) — Neural networks, training, optimization
    - [HFT Development](./hft-guide) — FIX parsing, backtesting, risk management
    - [Scientific Simulation](./simulation-guide) — Discrete-event modeling, resource scheduling

### How Long Does Each Phase Take?

Most developers reach basic proficiency in Phase 1 after one to two days of practice. Phase 2 typically requires three to five days, depending on prior experience with object-oriented programming and generics. Phase 3 concepts—especially ownership—may take one to two weeks to internalize fully, particularly for developers coming from garbage-collected languages.

The guides include "Try It Yourself" exercises for hands-on practice. Working through these exercises accelerates learning and reveals common pitfalls early.

### Quick Reference Links

Core guides in recommended order:

- [Variables](./variables) — `let`, `var`, and `const` declarations
- [Functions](./functions) — defining and calling functions, including generic functions
- [Control Flow](./control-flow) — `if`, `while`, `for`, `break`, `continue`
- [Strings & Literals](./raw-strings) — raw strings, escapes, numeric literals
- [Classes](./classes) — object-oriented programming, inheritance, and interfaces
- [Interfaces](./interfaces) — contracts, polymorphism, multiple inheritance
- [Enums](./enums) — algebraic data types and pattern matching
- [Generics](./generics) — type parameters, constraints, and monomorphization
- [Error Handling](./error-handling) — `Result<T, E>` and `?` operator
- [Pattern Matching](./pattern-matching) — exhaustive `switch`, payload extraction
- [Closures](./closures) — anonymous functions, captures, higher-order functions
- [Operator Overloading](./operator-overloading) — custom `+`, `-`, `*` behavior
- [Iterators](./iterators) — `for-in`, `Iterable<T>`, custom iterators
- [Ownership](./ownership) — memory safety, `Owned<T>`, borrows, regions
- [Modules](./modules) — multi-file projects and imports
- [File I/O](./file-io) — reading and writing files
- [Demo gallery](./gallery) — six runnable programs with generated screenshots
- [WebAssembly backend](./wasm-backend) — supported constructs, host imports, and limitations
- [Glossary](./glossary) — Titrate terminology and concepts

## Troubleshooting

### Build Fails with LLVM Link Error

**Problem**: The build fails with errors like `LLVM not found` or linking errors.

**Solution**: Install LLVM 23.1 development packages. On Ubuntu run `sudo apt install llvm-23-dev libclang-23-dev`. On macOS run `brew install llvm@23`.

### Compiler Fails to Find Standard Library

**Problem**: Running `trc hello.tr` shows errors about missing imports or undefined modules.

**Solution**: Ensure the `lib/tt` directory exists in the Titrate repository. The standard library must be present for imports to work. Run `cargo test --test stdlib_test` to verify the standard library works correctly.

### Native Compilation Produces No Output

**Problem**: The `--native` flag compiles but produces no executable file.

**Solution**: Check that LLVM development files are installed. The native backend requires `libclang` and LLVM libraries. Run `llvm-config --version` to verify LLVM is available.

### Program Runs but Output Is Missing

**Problem**: The program executes but nothing prints to the console.

**Solution**: Verify your program calls `io::println` or another output function. Check that the `main` function is marked `public`. Use `public fn main(): void` as the entry point.

### Stack Overflow or Memory Error

**Problem**: The program crashes with a stack overflow or memory allocation error.

**Solution**: Reduce recursion depth or use iterative algorithms instead. The bytecode VM has a limited stack size. For deep recursion compile with `--native --release` which uses native stack limits.

## Exploring the Standard Library

Titrate's standard library reaches full parity with the **C++ Standard Library** and the **Python Standard Library** (Phase 1-2). When you need functionality that you would find in C++'s `<algorithm>`, `<thread>`, `<coroutine>`, `<memory>`, `<format>`, `<concepts>`, or Python's `calendar`, `graphlib`, `lzma`, `crypt`, `imghdr`, `argparse`, `logging`, `asyncio`, or `multiprocessing`, there is almost certainly a Titrate equivalent already in `tt::`.

See the [Standard Library guide](./stdlib) for the full parity matrix, and the sidebar sections **C++ Standard Library Parity** and **Python Standard Library Parity** for the per-module references.
