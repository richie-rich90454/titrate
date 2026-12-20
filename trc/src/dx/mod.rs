//! Developer-experience commands: source formatting and linting.
//!
//! Both helpers are read-only with respect to program semantics: `fmt` only
//! rewrites whitespace and `lint` only reports advisory warnings.

pub mod fmt;
pub mod lint;
pub mod lsp;
