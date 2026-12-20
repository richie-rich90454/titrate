# Frequently Asked Questions

Common questions about Titrate, answered concisely. If you do not find what you are looking for, check the [guide](./getting-started) or open an issue on GitHub.

## What is Titrate?

Titrate is a statically typed, compiled programming language designed for clarity and safety. It compiles to bytecode that runs on its own virtual machine. Titrate emphasizes readable syntax, compile-time error checking, and a type system that catches bugs before your code runs.

## How is Titrate different from Rust / Python / C++?

| Aspect | Titrate | Rust | Python | C++ |
|--------|---------|------|--------|-----|
| Typing | Static, inferred | Static, inferred | Dynamic | Static |
| Memory | Ownership + regions | Ownership + borrow checker | GC | Manual |
| Compilation | Bytecode VM, LLVM native, WASM | Native | Interpreted | Native |
| Error handling | Result types | Result types | Exceptions | Exceptions |
| Null safety | Optional / Variant | `Option<T>` | None | Pointers |
| Generics | Monomorphization | Monomorphization | Duck typing | Templates |

Titrate takes inspiration from Rust's `Result` type and ownership model. The compiler enforces ownership, move and borrow rules and offers region-based allocation instead of a tracing garbage collector. It runs on a bytecode VM by default and can also compile to native code through LLVM or emit WebAssembly.

## Does Titrate have garbage collection?

No. Titrate has no tracing garbage collector by design: ownership, borrowing and region-based allocation are the memory model, and `Gc.collect()` is only a hint. The compiler inserts cleanup where values go out of scope, and the `Gc` module exposes the hint plus statistics for code that wants them.

## Can I use Titrate for web development?

Titrate can be used for backend web services - its standard library includes HTTP client and server modules, JSON parsing, and file I/O. It does not compile to ECMAScript, so it is not a frontend scripting replacement, but it can emit WebAssembly with `trc --wasm` for embedding in a host application.

## How does ownership work?

Titrate's ownership system is enforced by the compiler (move checking, borrowing, and region escape diagnostics). Variables declared with `let` are mutable by default - you can reassign them. Variables declared with `var` are also mutable but carry an explicit type. Use `const` for immutable bindings. See [Ownership](./ownership) for the full guide.

## What is the difference between `let`, `var`, and `const`?

- **`let`** declares a mutable variable with type inference — you can reassign it.
- **`var`** declares a mutable variable with explicit type — you can reassign it.
- **`const`** declares a compile-time constant (immutable) — the value must be known at compile time.

```titrate
let name = "Alice";          // mutable
var count: int = 0;          // mutable
const MAX = 100;             // compile-time constant (type inference)
```

Use `let` by default. Only reach for `var` when you genuinely need to reassign. Use `const` for values that should never change and can be computed at compile time.

## Why `name: Type` instead of `Type name`?

Titrate uses `name: Type` syntax for declarations, parameters, and return types. This follows the convention of languages like TypeScript, Swift, and Kotlin. It has practical benefits:

- **Readability** — the name comes first, which is what you care about most.
- **Consistency** — the colon always separates the name from the type, whether it is a variable, parameter, or return type.
- **Type inference** — when the type is omitted, the syntax still reads naturally: `let x = 5`.

## Does Titrate support exceptions?

No. Titrate uses `Result<T, E>` types for error handling instead of exceptions. This means the possibility of failure is visible in the function signature — you cannot accidentally ignore an error. Use `ok(value)` for success, `err(message)` for failure, and the `?` operator to propagate errors concisely. See [Error Handling](./error-handling) for the full guide.

## How do I handle null values?

Titrate has a `null` keyword as part of its type system. You can compare values to `null` directly:

```titrate
if (x == null) { ... }
if (x != null) { ... }
```

For a more explicit approach, use `Optional<T>` or `Variant` from the standard library to represent the absence of a value:

```titrate
let maybeName = Optional.of("Alice");
if (maybeName.isPresent()) {
    io::println(maybeName.get());
}
```

Using `Optional` or `Variant` forces you to check for presence before using the value, which eliminates null-related bugs at compile time.

## Can I call C libraries from Titrate?

Titrate supports a foreign function interface (FFI) through native function declarations. The VM exposes native functions using the `ModuleName_functionName` convention. However, directly calling arbitrary C libraries requires writing a native binding — this is an advanced feature and the API for creating custom native bindings is still evolving.

## How fast is Titrate?

Titrate runs on a bytecode VM by default and can compile ahead-of-time through LLVM (`trc --native --release`) or emit WebAssembly. Bytecode performance is comparable to other bytecode-compiled languages. The compiler performs optimizations like constant folding and dead code elimination. Generic code is monomorphized (like Rust and C++), so there is no runtime overhead for generics. Use the native backend for deployment or hot loops; published benchmark numbers are in [Benchmarks](./benchmarks).

## What platforms does Titrate support?

Titrate runs on any platform where its VM can be compiled. The reference implementation is written in Rust, so it supports:

- **Windows** (x86_64)
- **macOS** (x86_64, Apple Silicon)
- **Linux** (x86_64)

The VM is portable, and adding support for additional platforms is primarily a matter of compiling the Rust codebase for the target.

## How do I contribute to Titrate?

We welcome contributions! See the [Contributing Guide](./contributing) for the full process. In short:

1. Fork the repository
2. Create a feature branch
3. Make your changes (compiler, stdlib, or docs)
4. Run `cargo test --lib` and `cargo test --test stdlib_test`
5. Submit a pull request

## What is the difference between `Ok`/`Err` and `ok()`/`err()`?

Both create `Result` values, but they differ in usage:

- **`ok(value)`** and **`err(message)`** are constructor functions — use them to create `Result` instances in your code.
- **`Ok` and `Err`** are the enum variant names used in pattern matching and type-level discussion.

```titrate
let result = ok(42);         // constructing
let error = err("fail");     // constructing

switch result {
    case Ok(v) => io::println(Integer.toString(v));  // pattern matching
    case Err(e) => io::println(e);                    // pattern matching
}
```

In practice, use `ok()`/`err()` when building results and `Ok`/`Err` when destructuring them.

## Does Titrate support concurrency?

Titrate supports `async` functions and `await` expressions, plus the `concurrent` standard library module (futures, channels, synchronization primitives). The runtime is not fully preemptive: for example `Thread_spawn` runs the closure on the calling thread rather than a new OS thread. Concurrency remains an active area of development.

## How do I install third-party packages?

Titrate uses `pipette` as its build tool and package manager. To add a dependency to your project, edit `Titrate.toml`:

```toml
[dependencies]
mylib = { git = "https://github.com/example/mylib", tag = "v1.0.0" }
```

Then run:

```bash
pipette build
```

This fetches and compiles the dependency automatically. You can also reference local packages by path. See [Build Tool](./build-tool) for more details.

## Where can I learn more?

- [Getting Started](./getting-started) — install Titrate and write your first program
- [Language Guide](./variables) — comprehensive language reference
- [Standard Library](./stdlib) — what is available out of the box
- [Contributing](./contributing) — help improve Titrate
