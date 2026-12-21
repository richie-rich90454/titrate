//! Integration test: the Window wrapper creates, queries, presents, polls and
//! closes without an interactive display.
//!
//! The bytecode VM has no windowing backend, so `create()` is expected to
//! return its documented error here; a host with a real window backend (the
//! Windows native host) returns success instead. Both outcomes are accepted,
//! and the run is bounded so a stuck message loop fails the test.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use trc::analyzer;
use trc::bytecode;
use trc::lexer;
use trc::parser;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("trc should be inside the workspace")
        .to_path_buf()
}

fn run_source(source: &str) -> Result<Vec<String>, String> {
    let tokens = lexer::tokenize(source).map_err(|e| format!("lexer: {}", e))?;
    let ast = parser::parse(tokens).map_err(|e| format!("parser: {}", e))?;
    let root = workspace_root();
    let imported = bytecode::Compiler::load_imported_programs(&ast, &root)
        .map_err(|e| format!("imports: {}", e))?;
    let typed = analyzer::analyze_with_imports(&ast, &imported)
        .map(|(typed, _)| typed)
        .map_err(|errs| format!("analyzer: {:?}", errs))?;
    bytecode::execute_with_root(&typed, &root)
}

#[test]
fn window_lifecycle_without_a_display() {
    let source = r#"
import tt::graphics::Window;
import tt::graphics::Canvas;
import tt::lang::Result;
import tt::lang::Integer;

public fn main(): void {
    let w: Window = new Window("test", 8, 6);
    io::println(Integer.toString(w.width) + "x" + Integer.toString(w.height));
    io::println(w.isOpen() ? "open" : "closed");
    let c: Canvas = new Canvas(4, 3);
    let r: Result<bool, string> = w.create();
    if (r.isOk()) {
        io::println("created");
    } else {
        io::println(r.unwrapErr());
    }
    io::println(w.isOpen() ? "open" : "closed");
    io::println(w.present(c) ? "presented" : "not-presented");
    w.pushInput(65);
    io::println(Integer.toString(w.poll()));
    io::println(Integer.toString(w.poll()));
    w.close();
    io::println(w.isOpen() ? "open" : "closed");
    c.destroy();
}
"#;

    let start = Instant::now();
    let output = run_source(source).expect("program should run");
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "window program must not hang"
    );

    assert_eq!(output.len(), 8, "unexpected output: {:?}", output);
    assert_eq!(output[0], "8x6");
    assert_eq!(output[1], "closed");
    // create() either opens a real window or returns the documented error.
    if output[2] == "created" {
        assert_eq!(output[3], "open");
        assert_eq!(output[4], "presented");
    } else {
        assert_eq!(output[2], "windowing backend unavailable");
        assert_eq!(output[3], "closed");
        assert_eq!(output[4], "not-presented");
    }
    assert_eq!(output[5], "65");
    assert_eq!(output[6], "0");
    assert_eq!(output[7], "closed");
}
