//! Developer-experience commands: source formatting, linting, the language
//! server, the debug adapter and the interactive REPL.
//!
//! Most helpers are read-only with respect to program semantics: `fmt` only
//! rewrites whitespace, `lint` only reports advisory warnings, and `lsp`/`dap`
//! only talk to editors over stdio. `repl` evaluates input interactively and
//! keeps the definitions it accepts for the rest of the session.

pub mod dap;
pub mod fmt;
pub mod lint;
pub mod lsp;
pub mod repl;
