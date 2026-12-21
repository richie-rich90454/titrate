//! Differential tests for the shared TIR.
//!
//! For each conformance program and each inline sample this asserts the same
//! three things:
//!
//! 1. Lowering either succeeds, or fails with a pinned error (so gaps in
//!    coverage stay documented instead of silently changing).
//! 2. A successful lowering passes `TirProgram::validate` and its canonical
//!    dump is deterministic.
//! 3. The dump survives a round trip through canonical source: reprinting the
//!    AST and lowering it again yields the same TIR structure.
//!
//! There is no TIR -> VM or TIR -> LLVM path yet, so nothing here claims one.

use std::fs;
use std::path::PathBuf;

use trc::{ast, lexer, parser, tir};

fn conformance_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tests/stdlib/src/tests/conformance")
}

fn parse(source: &str) -> ast::Program {
    let tokens = lexer::tokenize(source).unwrap_or_else(|error| {
        panic!("tokenize failed: {}\n--- source ---\n{}", error, source)
    });
    parser::parse(tokens).unwrap_or_else(|error| {
        panic!("parse failed: {}\n--- source ---\n{}", error, source)
    })
}

fn lower(source: &str) -> Result<tir::TirProgram, String> {
    tir::lower(&parse(source))
}

/// Assert the full structural contract for a program TIR is expected to accept.
fn assert_lowers(name: &str, source: &str) {
    let program = parse(source);
    let lowered = tir::lower(&program).unwrap_or_else(|error| panic!("{}: lower failed: {}", name, error));
    lowered
        .validate()
        .unwrap_or_else(|error| panic!("{}: invalid TIR: {}", name, error));
    let dump = tir::dump(&lowered);
    let again = tir::lower(&program).expect("lower twice");
    assert_eq!(dump, tir::dump(&again), "{}: dump is not deterministic", name);
}

/// Assert lowering and that the TIR structure survives canonical reprinting.
fn assert_roundtrip(name: &str, source: &str) {
    assert_lowers(name, source);
    let program = parse(source);
    let dump = tir::dump(&tir::lower(&program).expect("already lowered"));
    let canonical = ast::pretty_print(&program);
    let reparsed = parse(&canonical);
    let roundtrip = tir::lower(&reparsed).unwrap_or_else(|error| {
        panic!("{}: lower failed after canonical reprint: {}\n{}", name, error, canonical)
    });
    assert_eq!(
        dump,
        tir::dump(&roundtrip),
        "{}: TIR changed after canonical reprint:\n{}",
        name,
        canonical
    );
}

/// The pinned outcome for one conformance file.
enum Outcome {
    /// TIR accepts the program; the full structural assertions run.
    Lowers,
    /// TIR rejects the program with this error substring.
    Rejects(&'static str),
}

/// Every file in the conformance suite, with the exact TIR outcome today.
/// When a construct becomes supported, move the file to `Lowers`.
const CONFORMANCE: &[(&str, Outcome)] = &[
    ("conformance_async.tr", Outcome::Rejects("does not support await expression")),
    ("conformance_casts.tr", Outcome::Lowers),
    ("conformance_collections.tr", Outcome::Rejects("does not support closure expression")),
    ("conformance_control_flow.tr", Outcome::Rejects("does not support enum declaration")),
    ("conformance_errors.tr", Outcome::Rejects("does not support error propagation expression")),
    ("conformance_functions.tr", Outcome::Rejects("does not support closure expression")),
    ("conformance_generics.tr", Outcome::Rejects("does not support closure expression")),
    ("conformance_generics_edge.tr", Outcome::Rejects("does not support interface declaration")),
    ("conformance_interfaces.tr", Outcome::Rejects("does not support interface declaration")),
    ("conformance_literals.tr", Outcome::Lowers),
    ("conformance_modules.tr", Outcome::Lowers),
    ("conformance_oo.tr", Outcome::Rejects("does not support interface declaration")),
    ("conformance_operators.tr", Outcome::Lowers),
    ("conformance_operators_edge.tr", Outcome::Lowers),
    ("conformance_optional.tr", Outcome::Rejects("does not support try/catch statement")),
    ("conformance_ownership.tr", Outcome::Rejects("does not support try/catch statement")),
    ("conformance_patterns.tr", Outcome::Rejects("does not support enum declaration")),
    ("conformance_regions.tr", Outcome::Rejects("does not support owned deref expression")),
    ("conformance_strings.tr", Outcome::Lowers),
    ("conformance_strings_edge.tr", Outcome::Lowers),
    ("conformance_tuples.tr", Outcome::Lowers),
];

#[test]
fn conformance_outcomes_are_pinned() {
    let mut files: Vec<String> = fs::read_dir(conformance_dir())
        .expect("read conformance directory")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("tr"))
        .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    files.sort();

    let mut pinned: Vec<&str> = CONFORMANCE.iter().map(|(name, _)| *name).collect();
    pinned.sort();
    assert_eq!(
        files, pinned,
        "every conformance file must be pinned in CONFORMANCE (and no stale entries)"
    );

    for (name, outcome) in CONFORMANCE {
        let source = fs::read_to_string(conformance_dir().join(name)).expect("read conformance file");
        match outcome {
            Outcome::Lowers => assert_roundtrip(name, &source),
            Outcome::Rejects(expected) => {
                let error = lower(&source).expect_err("expected TIR to reject this program");
                assert!(
                    error.contains(expected),
                    "{}: expected error containing {:?}, got {:?}",
                    name,
                    expected,
                    error
                );
            }
        }
    }
}

/// Inline programs for the constructs TIR desugars or extends beyond the
/// conformance files.
const SAMPLES: &[(&str, &str)] = &[
    (
        "constructors and super calls",
        r#"
        public class Base {
            public int v;
            public fn init(v: int) { this.v = v; }
            public fn get(): int { return this.v; }
        }
        public class Child extends Base {
            public fn init(v: int) { super.init(v); }
            public fn get(): int { return super.get() + 1; }
        }
        public fn main(): void {
            let c: Child = new Child(2);
            io::println(c.get());
        }
        "#,
    ),
    (
        "do-while with continue",
        r#"
        public fn main(): void {
            var i: int = 0;
            do {
                i = i + 1;
                if (i == 2) { continue; }
            } while (i < 3);
        }
        "#,
    ),
    (
        "range for keeps continue increment",
        r#"
        public fn main(): void {
            var sum: int = 0;
            for (i in 1..5) {
                if (i == 2) { continue; }
                sum = sum + i;
            }
            for (j in 1..=3) { sum = sum + j; }
        }
        "#,
    ),
    (
        "with resource and with-let",
        r#"
        public class Res {
            public bool closed;
            public fn init() { this.closed = false; }
            public fn close(): void { this.closed = true; }
        }
        public fn main(): void {
            let r: Res = new Res();
            with (r) { io::println(r.closed); }
            with (let x: Res = new Res()) { x.close(); }
        }
        "#,
    ),
    (
        "while-let over Result",
        r#"
        public fn main(): void {
            var r: Result<int, string> = Ok(1);
            while let n = r {
                io::println(n);
                r = Err("done");
            }
        }
        "#,
    ),
    (
        "tuple destructuring",
        r#"
        public fn main(): void {
            let pair: (int, string) = (1, "one");
            let (a, b) = pair;
            let (c, d): (int, string) = pair;
            io::println(b);
        }
        "#,
    ),
];

/// Lowered, but not round-tripped: the AST pretty-printer emits
/// `unsafe { ... };` for a block expression statement, which does not reparse
/// (a stray `;`). That is a printer limitation outside TIR; lowering itself is
/// still asserted here.
const LOWER_ONLY_SAMPLES: &[(&str, &str)] = &[(
    "unsafe and region blocks",
    r#"
    public fn main(): void {
        var x: int = 0;
        unsafe { x = x + 1; }
        region pool { x = x + 1; }
        io::println(x);
    }
    "#,
)];

#[test]
fn inline_samples_lower_and_roundtrip() {
    for (name, source) in SAMPLES {
        assert_roundtrip(name, source);
    }
}

#[test]
fn inline_samples_lower() {
    for (name, source) in LOWER_ONLY_SAMPLES {
        assert_lowers(name, source);
    }
}
