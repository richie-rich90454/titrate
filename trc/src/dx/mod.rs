//! Developer-experience commands: source formatting, linting, the language
//! server and the debug adapter.
//!
//! All helpers are read-only with respect to program semantics: `fmt` only
//! rewrites whitespace, `lint` only reports advisory warnings, and `lsp`/`dap`
//! only talk to editors over stdio.

pub mod dap;
pub mod fmt;
pub mod lint;
pub mod lsp;
