//! Integration test for the LLVM native backend (Phase 0).
//!
//! This test compiles `examples/hello.tr` to a native executable using
//! `trc --native`, runs the resulting binary, and asserts that the output
//! contains the expected "Hello, World!" line.
//!
//! Each test checks at runtime for LLVM development files and the
//! `titrate_native` static library, and skips with a warning when missing.
//! Build the prerequisites with:
//!   cargo build -p titrate_native

pub mod native_capability;

use std::env;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

// Both linking tests compile examples/hello.tr to the same
// examples/hello_native.exe, so serialize them; parallel runs race the
// linker (LNK1104) and flake.
static LINK_LOCK: Mutex<()> = Mutex::new(());

/// Locate the workspace root by walking up from CARGO_MANIFEST_DIR.
fn workspace_root() -> PathBuf {
    let manifest = env::var("CARGO_MANIFEST_DIR")
        .expect("CARGO_MANIFEST_DIR should be set by cargo");
    PathBuf::from(manifest)
        .parent()
        .map(|p| p.to_path_buf())
        .expect("trc should be inside the workspace")
}

/// Locate the built `trc` binary in `target/debug` or `target/release`.
fn trc_binary() -> Option<PathBuf> {
    let root = workspace_root();
    let exe_name = if cfg!(windows) { "trc.exe" } else { "trc" };

    for profile in &["debug", "release"] {
        let candidate = root.join("target").join(profile).join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[test]
fn native_hello_world_compiles_and_runs() {
    if !native_capability::native_ready(native_capability::LibProfile::Debug) {
        return;
    }
    let _guard = LINK_LOCK.lock().unwrap();
    let trc = trc_binary().expect(
        "trc binary not found; run `cargo build -p trc` first",
    );

    let hello_src = workspace_root().join("examples").join("hello.tr");
    assert!(
        hello_src.is_file(),
        "examples/hello.tr not found at {}",
        hello_src.display()
    );

    // Invoke `trc --native examples/hello.tr`.
    let compile_output = Command::new(&trc)
        .arg("--native")
        .arg(hello_src.to_str().unwrap())
        .output()
        .expect("failed to invoke trc");

    assert!(
        compile_output.status.success(),
        "trc --native failed.\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&compile_output.stdout),
        String::from_utf8_lossy(&compile_output.stderr),
    );

    // The native binary should be written next to the source file.
    let native_exe = if cfg!(windows) {
        hello_src
            .with_file_name("hello_native.exe")
    } else {
        hello_src.with_file_name("hello_native")
    };
    assert!(
        native_exe.is_file(),
        "native binary was not produced at {}",
        native_exe.display()
    );

    // Run the native binary and capture its stdout.
    let run_output = Command::new(&native_exe)
        .output()
        .expect("failed to run the native binary");

    assert!(
        run_output.status.success(),
        "native binary exited with status {:?}\nstdout: {}\nstderr: {}",
        run_output.status.code(),
        String::from_utf8_lossy(&run_output.stdout),
        String::from_utf8_lossy(&run_output.stderr),
    );

    let stdout = String::from_utf8_lossy(&run_output.stdout);
    assert!(
        stdout.contains("Hello, World!"),
        "expected output to contain 'Hello, World!', got:\n{}",
        stdout,
    );

    // Clean up the produced binary so the test is idempotent.
    let _ = std::fs::remove_file(&native_exe);
}

#[test]
fn explicit_method_type_args_specialize() {
    if !native_capability::native_ready(native_capability::LibProfile::Debug) {
        return;
    }
    let _guard = LINK_LOCK.lock().unwrap();
    let trc = trc_binary().expect("trc binary not found; run `cargo build -p trc` first");
    let dir = workspace_root().join("target").join("native_hello_type_args");
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    // `null` infers as void; without honouring the explicit `<string>` the
    // method is specialized with T=void and codegen rejects a void parameter.
    let source = r#"
public class Box {
    public fn init() { }
    public fn echo<T>(value: T): void {
        io::println("echo");
    }
}
public fn main(): void {
    let b: Box = new Box();
    b.echo<string>(null);
    io::println("ok");
}
"#;
    let src = dir.join("type_args.tr");
    std::fs::write(&src, source).expect("write source");
    let compile_output = Command::new(&trc)
        .arg("--native")
        .arg(src.to_str().unwrap())
        .current_dir(&dir)
        .output()
        .expect("invoke trc");
    assert!(
        compile_output.status.success(),
        "trc --native failed.\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&compile_output.stdout),
        String::from_utf8_lossy(&compile_output.stderr),
    );
    let exe = if cfg!(windows) {
        dir.join("type_args_native.exe")
    } else {
        dir.join("type_args_native")
    };
    let run_output = Command::new(&exe).output().expect("run native binary");
    let stdout = String::from_utf8_lossy(&run_output.stdout);
    assert!(run_output.status.success(), "native run failed: {}", stdout);
    assert!(stdout.contains("echo") && stdout.contains("ok"), "stdout: {}", stdout);
    let _ = std::fs::remove_file(&exe);
}

#[test]
fn native_compile_only_produces_object_file() {
    if !native_capability::native_ready(native_capability::LibProfile::LlvmOnly) {
        return;
    }
    // Lightweight smoke test: just verify that the codegen module can be
    // invoked and produces an object file. This skips the linker entirely,
    // which is useful for environments where a system linker is not on PATH.
    use trc::lexer;
    use trc::parser;
    use trc::analyzer;
    use trc::codegen::llvm;

    let source = r#"
public fn main(): void {
    io::println("Hello, World!");
}
"#;

    let tokens = lexer::tokenize(source).expect("tokenize failed");
    let ast = parser::parse(tokens).expect("parse failed");
    let typed_ast = analyzer::analyze(&ast).expect("analyze failed");

    let obj_path = env::temp_dir().join("trc_native_hello_test.o");
    llvm::compile(&typed_ast, &obj_path, false, &workspace_root()).expect("LLVM compile failed");

    assert!(
        obj_path.is_file(),
        "object file was not produced at {}",
        obj_path.display()
    );

    let _ = std::fs::remove_file(&obj_path);
}

#[test]
fn emit_ir_flag_writes_ll_file() {
    if !native_capability::native_ready(native_capability::LibProfile::Debug) {
        return;
    }
    let _guard = LINK_LOCK.lock().unwrap();
    let trc = trc_binary().expect(
        "trc binary not found; run `cargo build -p trc` first",
    );

    let hello_src = workspace_root().join("examples").join("hello.tr");
    assert!(
        hello_src.is_file(),
        "examples/hello.tr not found at {}",
        hello_src.display()
    );

    // Invoke `trc --native --emit-ir examples/hello.tr`. This should produce
    // both the native executable and the `.ll` IR file beside the source.
    let compile_output = Command::new(&trc)
        .arg("--native")
        .arg("--emit-ir")
        .arg(hello_src.to_str().unwrap())
        .output()
        .expect("failed to invoke trc");

    assert!(
        compile_output.status.success(),
        "trc --native --emit-ir failed.\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&compile_output.stdout),
        String::from_utf8_lossy(&compile_output.stderr),
    );

    // The `.ll` file is derived from the source stem: examples/hello.ll.
    let ll_path = hello_src.with_file_name("hello.ll");
    assert!(
        ll_path.is_file(),
        "LLVM IR file was not produced at {}",
        ll_path.display()
    );

    let ir = std::fs::read_to_string(&ll_path)
        .expect("failed to read the .ll file");
    assert!(
        ir.contains("define"),
        "expected LLVM IR to contain 'define', got:\n{}",
        ir
    );

    // Clean up the produced artifacts so the test is idempotent.
    let _ = std::fs::remove_file(&ll_path);
    let native_exe = if cfg!(windows) {
        hello_src.with_file_name("hello_native.exe")
    } else {
        hello_src.with_file_name("hello_native")
    };
    let _ = std::fs::remove_file(&native_exe);
}
