//! Shared typed intermediate representation for the Titrate compiler.
//!
//! The WASM backend now consumes TIR directly through
//! [`crate::codegen::wasm::compile_tir_to_wasm`]; the bytecode VM and LLVM
//! backends still lower independently from the AST.
//!
//! Scope: lowering is a single-program pass. The [`lower`] entry point sees
//! one [`crate::ast::Program`] and has no module tables, so module-qualified
//! calls (`Module.method`) are not resolved to declarations here: they lower
//! to `CallTarget::Native`/`External` carrying the dotted name, and the
//! consuming backend performs the final resolution. Passing module tables into
//! the lowerer was considered and rejected to keep TIR independent of the
//! module loader; do not add module-specific resolution to `lower.rs`.

mod lower;
pub mod integration;
mod types;

pub use lower::lower;
pub use types::*;
