//! Shared typed intermediate representation for the Titrate compiler.
//!
//! The WASM backend now consumes TIR directly through
//! [`crate::codegen::wasm::compile_tir_to_wasm`], and the LLVM backend has a
//! first TIR-consuming slice in [`crate::codegen::llvm::tir_lower`]; the
//! bytecode VM still lowers independently from the AST.
//!
//! Scope: lowering is a single-program pass. The [`lower`] entry point sees
//! one [`crate::ast::Program`] and has no module tables, so module-qualified
//! calls (`Module.method`) are not resolved to declarations here: they lower
//! to `CallTarget::Native`/`External` carrying the dotted name, and the
//! consuming backend performs the final resolution. Passing module tables into
//! the lowerer was considered and rejected to keep TIR independent of the
//! module loader; do not add module-specific resolution to `lower.rs`.
//!
//! # Coverage
//!
//! TIR mirrors the AST one-to-one where it can. Constructs that the VM already
//! desugars (ranges, `do`/`while`, `with`, `while let`, tuple destructuring) are
//! desugared during lowering into the same TIR shapes, so the desugared form
//! is still a pure function of the source.
//!
//! | Area | Lowered |
//! |------|---------|
//! | Declarations | functions, classes (fields, methods, constructors), globals/constants |
//! | Class features | single inheritance, field slots/offsets, vtables, `super.method` calls |
//! | Statements | block, expr, `let`/`const`, `if`, `while`, `for`, `return`, `break`, `continue` |
//! | Desugared statements | `do`/`while`, range `for`, `while let` (over `Result`), `with`, tuple destructuring, `unsafe`/`region` blocks, `switch` (literal/wildcard), `throw` inside `try`, `try`/`catch` |
//! | Expressions | literals, names, `this`, unit, unary/binary, assignment, cast, `is`, references, calls, fields, `new`, tuples, ternary, indexing (as a resolved-later native call) |
//!
//! Notes on the desugared forms:
//!
//! - A range `for` becomes a counter loop; `continue` is redirected to run the
//!   increment, matching the bytecode compiler.
//! - `while let v = e` assumes `e` is a `Result`: it lowers to
//!   `while (true) { let r = e; if (r.isErr()) break; let v = r.unwrap(); ... }`.
//!   TIR does not type-check the expression.
//! - `with (r) { ... }` binds the resource and appends `r.close()`.
//! - `unsafe`/`region` blocks are lowered only in statement position, as a
//!   plain block (the VM runs them as lexical scopes).
//! - `switch` becomes an `if`/`else if` chain over a temporary holding the
//!   subject. Literal and wildcard patterns are supported; constructor
//!   patterns need the VM's `MATCH_*` opcodes and are rejected.
//! - `a[i]` becomes a call to the placeholder native `__tir_index` (and
//!   `a[i] = v` to `__tir_index_set`); a backend resolves it once it knows the
//!   receiver's declared type.
//! - `try`/`catch` becomes a one-shot handler loop: `throw` assigns the value
//!   and a caught flag, then breaks. This catches throws lexically inside the
//!   try block only; a throw in a callee cannot unwind, and a `break` or
//!   `continue` in the try body that targeted an enclosing loop targets the
//!   handler loop instead.
//!
//! Not lowered (each fails with an error naming the construct):
//!
//! - `enum` and `interface` declarations: [`TirProgram`] has no table for them.
//! - C-style `for`, error propagation (`?`), `throw` outside a `try`.
//! - closures, async functions and `await`, range values outside a `for`,
//!   `super` outside a call, `Owned` boxing/deref, region allocation.
//!
//! The blocker for most of these is the shape of [`TirStmt`]/[`TirExpr`]:
//! `codegen/wasm` matches them exhaustively, so new variants require
//! coordinated changes there. They should be added together with their VM and
//! LLVM consumers rather than as dead variants.
//!
//! # Migration plan
//!
//! Goal: the VM and LLVM backends consume TIR instead of the AST. Ordered by
//! risk, lowest first.
//!
//! ## Bytecode VM
//!
//! 1. **Statement/expression mapping** (low risk): most existing
//!    [`TirStmt`]/[`TirExpr`] nodes already map onto existing opcodes
//!    (`LOAD_LOCAL`, `BINARY_*`, `CALL`, `JUMP_IF_FALSE`, ...). Locals are
//!    keyed by [`NameId`]; the frame builder assigns each a slot in declaration
//!    order, keeping parameters first and `this` at slot 0.
//! 2. **Desugared forms** (low risk): range `for`, `do`/`while`, `with`,
//!    `while let` and tuple destructuring already lower to plain TIR, so the VM
//!    can run them without new opcodes.
//! 3. **`switch`** (medium risk): literal/wildcard cases now lower to an `if`
//!    chain. Constructor patterns still need statement/pattern nodes carrying
//!    the VM's `MATCH_ENUM`/`MATCH_OK`/`MATCH_ERR` semantics and binding
//!    extraction; do that together with the wasm backend.
//! 4. **`throw`/`try`** (medium risk): throws inside a try now lower to a
//!    handler loop. Real cross-function unwinding still needs a statement
//!    pair so the VM can emit `PUSH_HANDLER`/`POP_HANDLER` around the try
//!    block.
//! 5. **Closures** (high risk): needs a function-value node and environment
//!    lowering; the VM currently builds closure objects from AST captures.
//! 6. **`enum`/`interface` tables** (high risk): needs new program tables and
//!    matching VM `EnumDef`/vtable entries.
//!
//! ## LLVM backend
//!
//! The first slice in [`crate::codegen::llvm::tir_lower`] proves items 1 and
//! the straight-line subset of the statement/expression mapping: scalar type
//! mapping, local slots, integer/boolean operators, assignment and `if`/`else`
//! with `return`. It rejects everything else explicitly and never falls back
//! to the AST path.
//!
//! 1. **Types** (low risk, proven for scalars): [`TirType`] already carries
//!    named/prelude types, references and tuples; map primitives through
//!    [`Primitive`] sizes.
//! 2. **Class layouts and vtables** (medium risk): [`ClassLayout`] gives field
//!    slots/offsets and [`VTable`] gives method targets; emit vtable globals and
//!    lower `CallTarget::Virtual` to indirect calls.
//! 3. **Enums and interfaces** (high risk): tagged-union layout and vtable
//!    merging need tables TIR does not have yet.
//! 4. **Exceptions and closures** (high risk): landing pads and environment
//!    structs, mirroring the VM work above.

mod lower;
pub mod integration;
mod pretty;
mod types;

pub use lower::lower;
pub use pretty::dump;
pub use types::*;
