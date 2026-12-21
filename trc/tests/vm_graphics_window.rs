//! Integration test: on the bytecode VM, `tt::graphics::Window` opens a real
//! (hidden) Win32 window on Windows and keeps the documented error elsewhere.
//!
//! The window is created hidden so the test never flashes UI: the library
//! reads `TITRATE_WINDOW_HIDDEN` because an integration test runs against a
//! normal library build where `cfg!(test)` is false.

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
fn vm_window_create_present_poll_close() {
    std::env::set_var("TITRATE_WINDOW_HIDDEN", "1");
    let source = r#"
import tt::graphics::Window;
import tt::graphics::Canvas;
import tt::lang::Result;
import tt::lang::Integer;

public fn main(): void {
    let w: Window = new Window("vm", 8, 6);
    let c: Canvas = new Canvas(4, 3);
    let r: Result<bool, string> = w.create();
    if (r.isOk()) { io::println("created"); } else { io::println(r.unwrapErr()); }
    io::println(w.present(c) ? "presented" : "not-presented");
    w.pushInput(66);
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

    assert_eq!(output.len(), 5, "unexpected output: {:?}", output);
    if cfg!(windows) {
        assert_eq!(output[0], "created");
        assert_eq!(output[1], "presented");
    } else {
        assert_eq!(output[0], "windowing backend unavailable");
        assert_eq!(output[1], "not-presented");
    }
    assert_eq!(output[2], "66");
    assert_eq!(output[3], "0");
    assert_eq!(output[4], "closed");
}
