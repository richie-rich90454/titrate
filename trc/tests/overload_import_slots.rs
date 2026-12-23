//! Regression tests for module functions that share a name.
//!
//! `register_module_declarations` keys functions by `<module>.<name>`, so
//! overloads collide on one key while each still gets its own function slot.
//! The compile pass used to compile every same-name/same-arity body into every
//! matching slot, producing a chunk whose local indices exceeded the slot's
//! recorded local count. Importing `tt::os::Pty` (which declares two arity-1
//! `spawn` overloads) failed bytecode verification before even being called.

use std::fs;
use std::path::{Path, PathBuf};

use trc::bytecode;
use trc::lexer;
use trc::parser;

fn run_in(root: &Path, src: &str) -> Result<String, String> {
    let tokens = lexer::tokenize(src).map_err(|e| e.to_string())?;
    let ast = parser::parse(tokens).map_err(|e| e.to_string())?;
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler
        .compile_with_modules(&ast, root)
        .map_err(|e| e.to_string())?;
    let mut vm = bytecode::Vm::new();
    vm.set_working_dir(root.to_path_buf());
    vm.load_program(compiled);
    vm.run().map_err(|e| e.to_string())?;
    Ok(vm.output.join("\n"))
}

fn case_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "trc_overload_slots_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Importing a module with same-arity overloads must verify and run even when
/// no overload is called.
#[test]
fn importing_pty_alone_runs() {
    let root = PathBuf::from("..");
    let out = run_in(
        &root,
        r#"
import tt::os::Pty;
public fn main(): void {
    io::println("ok");
}
"#,
    )
    .expect("importing tt::os::Pty should compile and run");
    assert_eq!(out, "ok");
}

/// Two modules exporting the same short name with different signatures keep
/// resolving by exact parameter match.
#[test]
fn same_name_from_two_modules_resolves_by_signature() {
    let dir = case_dir("two_modules");
    fs::write(
        dir.join("alpha.tr"),
        "public fn pick(x: int): string { return \"alpha-int\"; }\n",
    )
    .expect("write alpha");
    fs::write(
        dir.join("beta.tr"),
        "public fn pick(x: string): string { return \"beta-string\"; }\n",
    )
    .expect("write beta");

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

/// A module declaring two same-arity overloads plus a same-named function in
/// another module: importing both must not corrupt any function slot.
#[test]
fn overloaded_module_import_verifies() {
    let dir = case_dir("overloaded_module");
    fs::write(
        dir.join("overloaded.tr"),
        r#"
public fn spawn(count: int): int { return count + 1; }
public fn spawn(command: string): int { return String.length(command); }
"#,
    )
    .expect("write overloaded");
    fs::write(
        dir.join("other.tr"),
        "public fn spawn(n: int): int { return n + 1; }\n",
    )
    .expect("write other");

    let out = run_in(
        &dir,
        r#"
import overloaded;
import other;
public fn main(): void {
    io::println("ok");
}
"#,
    )
    .expect("importing overloaded modules should verify and run");
    assert_eq!(out, "ok");
}
