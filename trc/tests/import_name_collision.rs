//! Regression tests for unqualified calls when two imported modules export a
//! function with the same short name.
//!
//! Imported free functions used to live in one flat symbol table keyed by
//! short name, so each import overwrote the previous entry and `sum(...)`
//! silently dispatched to whichever module was imported last. These tests pin
//! down the resolution rules:
//! - an exact declared-parameter match wins over import order,
//! - two equally matching candidates are an ambiguity error,
//! - a uniquely named import keeps working.

use std::fs;
use std::path::{Path, PathBuf};

use trc::bytecode;
use trc::lexer;
use trc::parser;

fn case_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "trc_import_collision_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_modules(dir: &Path, files: &[(&str, &str)]) {
    for (name, src) in files {
        fs::write(dir.join(name), src).expect("write module");
    }
}

/// Compile `main_src` with `dir` as module root and run it, returning stdout.
fn run_in(dir: &Path, main_src: &str) -> Result<String, String> {
    let tokens = lexer::tokenize(main_src).map_err(|e| e.to_string())?;
    let ast = parser::parse(tokens).map_err(|e| e.to_string())?;
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler
        .compile_with_modules(&ast, dir)
        .map_err(|e| e.to_string())?;
    let mut vm = bytecode::Vm::new();
    vm.set_working_dir(dir.to_path_buf());
    vm.load_program(compiled);
    vm.run().map_err(|e| e.to_string())?;
    Ok(vm.output.join("\n"))
}

const ALPHA: &str = r#"
public fn pick(x: int): string { return "alpha-int"; }
"#;

const BETA: &str = r#"
public fn pick(x: string): string { return "beta-string"; }
"#;

#[test]
fn exact_parameter_match_wins_regardless_of_import_order() {
    let dir = case_dir("exact");
    write_modules(&dir, &[("alpha.tr", ALPHA), ("beta.tr", BETA)]);

    // beta imported last: the old flat table would make every `pick` call
    // resolve to beta's string overload.
    let out = run_in(
        &dir,
        r#"
import alpha;
import beta;
public fn main(): void {
    io::println(pick(5));
    io::println(pick("hello"));
}
"#,
    )
    .expect("run");
    assert!(out.contains("alpha-int"), "got: {}", out);
    assert!(out.contains("beta-string"), "got: {}", out);
}

#[test]
fn exact_parameter_match_wins_with_reversed_import_order() {
    let dir = case_dir("exact_reversed");
    write_modules(&dir, &[("alpha.tr", ALPHA), ("beta.tr", BETA)]);

    let out = run_in(
        &dir,
        r#"
import beta;
import alpha;
public fn main(): void {
    io::println(pick("hello"));
    io::println(pick(5));
}
"#,
    )
    .expect("run");
    assert!(out.contains("beta-string"), "got: {}", out);
    assert!(out.contains("alpha-int"), "got: {}", out);
}

#[test]
fn ambiguous_call_reports_candidate_modules() {
    let dir = case_dir("ambiguous");
    write_modules(
        &dir,
        &[
            (
                "alpha.tr",
                "public fn dup(a: int, b: int): string { return \"alpha\"; }\n",
            ),
            (
                "beta.tr",
                "public fn dup(a: int, b: int): string { return \"beta\"; }\n",
            ),
        ],
    );

    let err = run_in(
        &dir,
        r#"
import alpha;
import beta;
public fn main(): void {
    io::println(dup(1, 2));
}
"#,
    )
    .expect_err("expected an ambiguity error");
    assert!(err.contains("ambiguous"), "got: {}", err);
    assert!(err.contains("alpha"), "got: {}", err);
    assert!(err.contains("beta"), "got: {}", err);
}

#[test]
fn uniquely_named_import_still_resolves() {
    let dir = case_dir("unique");
    write_modules(
        &dir,
        &[(
            "solo.tr",
            "public fn only(x: int): string { return \"only-\" + Integer.toString(x); }\n",
        )],
    );

    let out = run_in(
        &dir,
        r#"
import solo;
public fn main(): void {
    io::println(only(7));
}
"#,
    )
    .expect("run");
    assert!(out.contains("only-7"), "got: {}", out);
}
