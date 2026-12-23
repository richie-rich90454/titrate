//! Regression tests for unqualified-call scoping across modules.
//!
//! The candidate pool for a bare call must be the current module's own
//! declarations plus its direct imports (see `docs/guide/modules.md`). Two
//! ways that used to break:
//! - a generic specialization compiled in its defining module but instantiated
//!   from another module saw the *caller's* imports;
//! - explicit call-site type arguments were ignored, so `reverse<int>(...)`
//!   could match a non-generic `reverse` from an unrelated import.

use std::fs;
use std::path::{Path, PathBuf};

use trc::bytecode;
use trc::lexer;
use trc::parser;

fn case_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "trc_module_scope_{}_{}",
        name,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_modules(dir: &Path, files: &[(&str, &str)]) {
    for (name, src) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create module dir");
        }
        fs::write(path, src).expect("write module");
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

/// A generic class in a library module calls a bare `toString` on its generic
/// field. The instantiating module imports unrelated `Integer`/`Double`
/// modules that also export a one-argument `toString`; those must not leak
/// into the library module's candidate pool.
#[test]
fn generic_class_call_does_not_see_callers_imports() {
    let dir = case_dir("generic_class");
    write_modules(
        &dir,
        &[
            (
                "lib/tt/lang/Integer.tr",
                "public fn toString(value: int): string { return \"int\"; }\n",
            ),
            (
                "lib/tt/lang/Double.tr",
                "public fn toString(value: double): string { return \"double\"; }\n",
            ),
            (
                "box.tr",
                r#"
public class Box<T> {
    public T value;

    public fn init(value: T) {
        this.value = value;
    }

    public fn describe(): string {
        return "[" + toString(this.value) + "]";
    }
}

public fn makeBox<T>(value: T): Box<T> {
    return new Box<T>(value);
}
"#,
            ),
        ],
    );

    let out = run_in(
        &dir,
        r#"
import box;
import tt::lang::Integer;
import tt::lang::Double;

public fn main(): void {
    let a: Box<int> = makeBox<int>(42);
    io::println(a.describe());
    let b: Box<string> = makeBox<string>("hi");
    io::println(b.describe());
}
"#,
    )
    .expect("library module must resolve its own bare toString, not the caller's imports");
    assert!(out.contains("[42]"), "got: {}", out);
    assert!(out.contains("[hi]"), "got: {}", out);
}

/// Explicit type arguments select the generic candidate: `pick<int>` must
/// bind to `alpha.pick<T>`, never to the non-generic `beta.pick(int)` that an
/// argument-type match would otherwise prefer.
#[test]
fn explicit_type_args_select_the_generic_candidate() {
    let dir = case_dir("explicit_type_args");
    write_modules(
        &dir,
        &[
            (
                "alpha.tr",
                "public fn pick<T>(x: T): string { return \"generic\"; }\n",
            ),
            (
                "beta.tr",
                "public fn pick(x: int): string { return \"int\"; }\n",
            ),
        ],
    );

    let out = run_in(
        &dir,
        r#"
import alpha;
import beta;

public fn main(): void {
    io::println(pick<int>(5));
    io::println(pick(5));
}
"#,
    )
    .expect("run");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.first().copied(), Some("generic"), "got: {}", out);
    assert_eq!(lines.get(1).copied(), Some("int"), "got: {}", out);
}
