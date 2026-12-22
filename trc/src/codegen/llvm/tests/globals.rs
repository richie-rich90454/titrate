use super::super::*;
use crate::lexer;
use crate::parser;

/// Two modules may each declare a global with the same name (`_cache` exists
/// in both `tt::io::Linecache` and `tt::lang::DataFile`). The VM mangles module
/// globals, so they are distinct values; the native backend must not merge them
/// into one LLVM global. Merging made Linecache's `HashMap<string,
/// ArrayList<string>>` share storage with DataFile's `HashMap<string,
/// JsonValue>`, so a `get` returned a JsonValue header reinterpreted as an
/// ArrayList and element access faulted.
#[test]
fn same_named_globals_in_different_modules_stay_distinct() {
    // Place the scratch root under the workspace `target/` so module
    // resolution finds the repository's `lib/tt` through an ancestor.
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("trc is inside the workspace");
    let root = workspace.join("target").join(format!(
        "titrate_globals_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&root).expect("create temp dir");
    std::fs::write(
        root.join("a.tr"),
        r#"
        import tt::util::HashMap;
        var _cache: HashMap<string, int> = new HashMap<string, int>();
        public fn aSize(): int { return _cache.size(); }
        "#,
    )
    .expect("write a.tr");
    std::fs::write(
        root.join("b.tr"),
        r#"
        import tt::util::HashMap;
        var _cache: HashMap<string, string> = new HashMap<string, string>();
        public fn bSize(): int { return _cache.size(); }
        "#,
    )
    .expect("write b.tr");

    let result = (|| -> Result<String, String> {
        let source = r#"
            import a;
            import b;
            public fn main(): void {
                let n: int = aSize() + bSize();
            }
        "#;
        let tokens = lexer::tokenize(source).map_err(|e| format!("tokenize: {}", e))?;
        let program = parser::parse(tokens).map_err(|e| format!("parse: {}", e))?;
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "test");
        backend.compile_program_to_ir_text(&program, &root)
    })();
    let _ = std::fs::remove_dir_all(&root);
    let ir = result.expect("multi-module program should compile");

    let cache_globals: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with('@') && l.contains("_cache ="))
        .collect();
    assert_eq!(
        cache_globals.len(),
        2,
        "each module's `_cache` needs its own global, got {:?}\n{}",
        cache_globals,
        ir
    );
    assert_ne!(cache_globals[0], cache_globals[1], "globals were merged");
}
