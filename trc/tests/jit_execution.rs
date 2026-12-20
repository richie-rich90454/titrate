//! Integration tests for the `--jit` execution path.
//!
//! These run the real `trc` binary twice: once with the bytecode VM and once
//! with `--jit`, and require identical program output. The JIT path is allowed
//! to fall back to the VM only with an explicit diagnostic on stderr.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn write_program(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("trc_jit_exec_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join(name);
    fs::write(&path, source).expect("write program");
    path
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_trc"))
        .args(args)
        .output()
        .expect("run trc")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

/// Whether this test build can actually compile native code.
fn jit_backend_available() -> bool {
    cfg!(feature = "jit")
        && cfg!(any(target_arch = "x86_64", target_arch = "x86"))
        && !cfg!(target_arch = "wasm32")
}

const SUPPORTED: &str = r#"
public fn main(): void {
    io::println("hello from jit");
    let x = 2 + 3 * 4;
    io::println(x);
    var i: int = 0;
    while (i < 3) {
        io::println(i);
        i = i + 1;
    }
}
"#;

const UNSUPPORTED: &str = r#"
public fn add(a: int, b: int): int {
    return a + b;
}

public fn main(): void {
    io::println(add(2, 3));
}
"#;

#[test]
fn jit_produces_the_same_output_as_the_vm() {
    let path = write_program("supported.tr", SUPPORTED);
    let path = path.to_str().expect("utf-8 path");

    let vm = run(&[path]);
    let jit = run(&["--jit", path]);

    assert!(vm.status.success(), "vm failed: {}", stderr(&vm));
    assert!(jit.status.success(), "jit run failed: {}", stderr(&jit));
    assert!(!stdout(&vm).is_empty(), "the test program should print something");
    assert_eq!(stdout(&jit), stdout(&vm));

    if jit_backend_available() {
        assert!(
            !stderr(&jit).contains("falling back"),
            "supported program should run natively, not fall back: {}",
            stderr(&jit)
        );
    }
}

#[test]
fn unsupported_constructs_fall_back_explicitly() {
    let path = write_program("unsupported.tr", UNSUPPORTED);
    let path = path.to_str().expect("utf-8 path");

    let vm = run(&[path]);
    let jit = run(&["--jit", path]);

    assert!(jit.status.success(), "jit run failed: {}", stderr(&jit));
    assert_eq!(stdout(&jit), stdout(&vm));
    assert!(
        stderr(&jit).contains("falling back to the VM"),
        "fallback must be explicit, got stderr: {}",
        stderr(&jit)
    );
}
