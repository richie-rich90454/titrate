//! Regression: a module's own class must shadow same-named classes from
//! imports, exactly as its own functions do. Before the fix, `new Widget(...)`
//! inside Owner.tr could bind to Other.tr's Widget, producing calls to methods
//! that do not exist on the constructed object.
//!
//! Each test builds a throwaway module tree in the OS temp dir, compiles a
//! `main` that imports both modules, and runs it on the bytecode VM. Both the
//! generic-function and the class case are covered because they are resolved
//! by different tables in the compiler.
//!
//! Run with `cargo test -p trc --test class_shadow`.

use std::path::Path;
use trc::bytecode;
use trc::lexer;
use trc::parser;

/// Compile `source` with module resolution rooted at `root`, run it in a fresh
/// VM, and return the captured output lines.
///
/// `root` is the directory that contains the `generic_shadow/` or
/// `class_shadow/` package written by each test, which is what makes
/// `import generic_shadow::Owner;` resolve.
fn run_main(source: &str, root: &Path) -> Result<Vec<String>, String> {
    let tokens = lexer::tokenize(source).map_err(|e| format!("tokenize: {}", e))?;
    let ast = parser::parse(tokens).map_err(|e| format!("parse: {}", e))?;
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler.compile_with_modules(&ast, root)?;
    let mut vm = bytecode::Vm::new();
    vm.set_working_dir(root.to_path_buf());
    vm.load_program(compiled);
    vm.run()?;
    Ok(vm.output)
}

#[test]
fn module_own_generic_shadows_imported_generic() {
    // Per-process temp root so parallel test processes cannot collide.
    let root = std::env::temp_dir().join(format!("titrate_generic_shadow_{}", std::process::id()));
    let dir = root.join("generic_shadow");
    std::fs::create_dir_all(&dir).expect("create module dir");
    // Owner's pick<T>(T, int) must win over Other's pick<T>(ArrayList<T>, int);
    // a resolution bug would pick the imported overload and return "other".
    std::fs::write(
        dir.join("Owner.tr"),
        r#"
public fn pick<T>(value: T, n: int): string {
    return "owner:" + value.toString();
}
public fn usePick(): string {
    return pick<int>(1, 2);
}
"#,
    )
    .expect("write Owner.tr");
    std::fs::write(
        dir.join("Other.tr"),
        r#"
public fn pick<T>(values: ArrayList<T>, n: int): string {
    return "other";
}
"#,
    )
    .expect("write Other.tr");

    let main = r#"
import generic_shadow::Owner;
import generic_shadow::Other;
public fn main(): void {
    io::println(Owner.usePick());
}
"#;
    let output = run_main(main, &root).expect("compile and run");
    assert_eq!(output, vec!["owner:1".to_string()]);
    // Best effort: a leftover temp dir would be harmless.
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn module_own_class_shadows_imported_class() {
    // Per-process temp root so parallel test processes cannot collide.
    let root = std::env::temp_dir().join(format!("titrate_class_shadow_{}", std::process::id()));
    let dir = root.join("class_shadow");
    std::fs::create_dir_all(&dir).expect("create module dir");
    // Both modules export a class named Widget but with different constructors
    // and methods. Owner.make() constructs its own Widget and calls
    // localOnly(), which only exists on that class.
    std::fs::write(
        dir.join("Owner.tr"),
        r#"
public class Widget {
    public int tag;
    public fn init(tag: int) { this.tag = tag; }
    public fn localOnly(): int { return this.tag + 1; }
}
public fn make(): int {
    let w: Widget = new Widget(4);
    return w.localOnly();
}
"#,
    )
    .expect("write Owner.tr");
    std::fs::write(
        dir.join("Other.tr"),
        r#"
public class Widget {
    public string name;
    public fn init(name: string) { this.name = name; }
    public fn importedOnly(): string { return this.name; }
}
"#,
    )
    .expect("write Other.tr");

    let main = r#"
import class_shadow::Owner;
import class_shadow::Other;
public fn main(): void {
    io::println(Owner.make());
}
"#;
    let output = run_main(main, &root).expect("compile and run");
    assert_eq!(output, vec!["5".to_string()]);
    // Best effort: a leftover temp dir would be harmless.
    std::fs::remove_dir_all(&root).ok();
}
