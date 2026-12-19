//! Regression: direct mutual tail recursion must keep the native stack flat in
//! a DEFAULT (debug, -O0) `trc --native` build. `isEven` and `isOdd` call each
//! other 1,000,000 times; a self-recursion-only loop cannot help here, so the
//! backend marks eligible direct calls `musttail`, which guarantees frame
//! reuse at any optimization level.
//!
//! The native test checks at runtime for LLVM development files and the debug
//! `titrate_native` library and skips with a warning when either is absent.
//! Build the prerequisites with:
//!   cargo build -p titrate_native

pub mod native_capability;

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

use trc::bytecode;
use trc::lexer;
use trc::parser;

const DEPTH: u64 = 1_000_000;

fn source() -> String {
    format!(
        r#"fn isEven(n: int): bool {{
    if (n == 0) {{
        return true;
    }}
    return isOdd(n - 1);
}}

fn isOdd(n: int): bool {{
    if (n == 0) {{
        return false;
    }}
    return isEven(n - 1);
}}

public fn main(): void {{
    io::println(isEven({}) ? "even" : "odd");
}}
"#,
        DEPTH
    )
}

/// Run the same program on the bytecode VM to get the reference output.
fn vm_output() -> String {
    let src = source();
    let tokens = lexer::tokenize(&src).expect("lex error");
    let ast = parser::parse(tokens).expect("parse error");
    let root_dir = PathBuf::from("..");
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler
        .compile_with_modules(&ast, &root_dir)
        .expect("compiler error");
    let mut vm = bytecode::Vm::new();
    vm.set_working_dir(root_dir);
    vm.load_program(compiled);
    vm.run().expect("vm run error (TCO frames exhausted?)");
    vm.output.join("\n").trim_end().to_string()
}

// Linking is serialized to avoid LNK1104 on concurrent temp-output writes.
static LINK_LOCK: Mutex<()> = Mutex::new(());

fn workspace_root() -> PathBuf {
    PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("trc inside workspace")
        .to_path_buf()
}

fn trc_binary() -> Option<PathBuf> {
    let root = workspace_root();
    let exe = if cfg!(windows) { "trc.exe" } else { "trc" };
    for profile in &["debug", "release"] {
        let candidate = root.join("target").join(profile).join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[test]
fn native_o0_mutual_tail_recursion_one_million() {
    if !native_capability::native_ready(native_capability::LibProfile::Debug) {
        return;
    }
    let _guard = LINK_LOCK.lock().unwrap();
    let trc = trc_binary().expect("trc binary not found; run `cargo build -p trc` first");
    let dir = env::temp_dir();
    let src_path = dir.join("trc_tco_mutual.tr");
    fs::write(&src_path, source()).expect("failed to write repro source");

    // Deliberately no --release: the generated code must be -O0.
    let compile_output = Command::new(&trc)
        .arg("--native")
        .arg(&src_path)
        .current_dir(&dir)
        .output()
        .expect("failed to invoke trc");
    assert!(
        compile_output.status.success(),
        "trc --native (-O0) failed.\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&compile_output.stdout),
        String::from_utf8_lossy(&compile_output.stderr),
    );

    let exe_name = if cfg!(windows) {
        "trc_tco_mutual_native.exe"
    } else {
        "trc_tco_mutual_native"
    };
    let native_exe = dir.join(exe_name);
    assert!(
        native_exe.is_file(),
        "native binary not produced at {}",
        native_exe.display()
    );

    let run_output = Command::new(&native_exe)
        .current_dir(&dir)
        .output()
        .expect("failed to run native binary");
    assert!(
        run_output.status.success(),
        "native -O0 binary exited {:?} (stack overflow?).\nstdout: {}\nstderr: {}",
        run_output.status.code(),
        String::from_utf8_lossy(&run_output.stdout),
        String::from_utf8_lossy(&run_output.stderr),
    );

    let native_stdout = String::from_utf8_lossy(&run_output.stdout)
        .replace("\r\n", "\n")
        .trim_end()
        .to_string();
    assert_eq!(native_stdout, "even");
    assert_eq!(native_stdout, vm_output(), "native -O0 output must match VM");

    let _ = fs::remove_file(&src_path);
    let _ = fs::remove_file(&native_exe);
}
