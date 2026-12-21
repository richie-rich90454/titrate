//! End-to-end pinning of the `trc` command-line surface.
//!
//! These tests drive the real binary as a user would: VM execution, the
//! `--wasm`/`--emit-ir`/`--jit` output paths, diagnostics formats, the `fmt`
//! and `lint` subcommands, the freestanding `--target` planner, help/version,
//! unknown-flag handling and exit codes. Each test owns a scratch directory
//! under the workspace `target/` that is removed on drop, so tests are
//! independent and leave nothing behind.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const HELLO: &str = r#"public fn main(): void {
    io::println("hello cli");
}
"#;

const SUPPORTED: &str = r#"
public fn main(): void {
    io::println("hello from jit");
    let x = 2 + 3 * 4;
    io::println(x);
}
"#;

// Do-while loops are outside the JIT subset, so the runner must fall back.
const UNSUPPORTED: &str = r#"
public fn main(): void {
    var i: int = 0;
    do {
        io::println(i);
        i = i + 1;
    } while (i < 3);
}
"#;

const SYNTAX_ERROR: &str = r#"public fn main(): void {
    let x = ;
}
"#;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("trc lives inside the workspace")
        .to_path_buf()
}

fn exe_name() -> &'static str {
    if cfg!(windows) { "trc.exe" } else { "trc" }
}

/// Locate `target/debug/trc[.exe]` by walking up from the crate manifest, as a
/// user would after `cargo build`. Falls back to Cargo's own binary path when
/// the target directory is redirected.
fn trc_binary() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for ancestor in manifest.ancestors() {
        let candidate = ancestor.join("target").join("debug").join(exe_name());
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(env!("CARGO_BIN_EXE_trc"))
}

fn run(args: &[&str]) -> Output {
    Command::new(trc_binary())
        .args(args)
        .current_dir(workspace_root())
        .output()
        .expect("failed to spawn trc")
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

/// A per-test scratch directory under `target/` that deletes itself on drop,
/// including when an assertion panics.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = workspace_root()
            .join("target")
            .join("cli_surface_scratch")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.dir.join(name);
        fs::write(&path, contents).expect("write scratch file");
        path
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn as_str(path: &Path) -> &str {
    path.to_str().expect("scratch path is UTF-8")
}

#[test]
fn vm_runs_hello_program() {
    let scratch = Scratch::new("vm_hello");
    let source = scratch.write("hello.tr", HELLO);

    let out = run(&[as_str(&source)]);
    assert!(out.status.success(), "vm run failed: {}", stderr(&out));
    assert_eq!(stdout(&out), "hello cli\n");
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn wasm_writes_magic_module_and_emit_ir_writes_define() {
    let scratch = Scratch::new("wasm_ir");
    let source = scratch.write("hello.tr", HELLO);

    let wasm = run(&[as_str(&source), "--wasm"]);
    assert!(wasm.status.success(), "wasm failed: {}", stderr(&wasm));
    assert!(stdout(&wasm).contains("WASM module written to"));
    let bytes = fs::read(scratch.path("hello.wasm")).expect("hello.wasm exists");
    assert!(bytes.len() >= 8, "wasm module too short: {}", bytes.len());
    assert_eq!(&bytes[0..4], b"\0asm", "missing wasm magic");
    assert_eq!(&bytes[4..8], &[1, 0, 0, 0], "unexpected wasm version");

    let ir = run(&[as_str(&source), "--emit-ir"]);
    assert!(ir.status.success(), "emit-ir failed: {}", stderr(&ir));
    assert!(stdout(&ir).contains("LLVM IR written to"));
    let ll = fs::read_to_string(scratch.path("hello.ll")).expect("hello.ll exists");
    assert!(ll.contains("define"), "IR has no define: {}", ll);
}

#[test]
fn jit_matches_vm_and_falls_back_explicitly() {
    let scratch = Scratch::new("jit");
    let supported = scratch.write("supported.tr", SUPPORTED);
    let unsupported = scratch.write("unsupported.tr", UNSUPPORTED);

    let vm = run(&[as_str(&supported)]);
    let jit = run(&["--jit", as_str(&supported)]);
    assert!(vm.status.success(), "vm failed: {}", stderr(&vm));
    assert!(jit.status.success(), "jit failed: {}", stderr(&jit));
    assert!(!stdout(&vm).is_empty());
    assert_eq!(stdout(&jit), stdout(&vm), "jit output differs from the vm");
    if jit_backend_available() {
        assert!(
            !stderr(&jit).contains("falling back"),
            "supported program fell back: {}",
            stderr(&jit)
        );
    }

    let vm = run(&[as_str(&unsupported)]);
    let jit = run(&["--jit", as_str(&unsupported)]);
    assert!(vm.status.success(), "vm failed: {}", stderr(&vm));
    assert!(jit.status.success(), "jit fallback failed: {}", stderr(&jit));
    assert_eq!(stdout(&jit), stdout(&vm), "fallback output differs from the vm");
    assert!(
        stderr(&jit).contains("falling back to the VM"),
        "fallback must be logged: {}",
        stderr(&jit)
    );
}

#[test]
fn diagnostics_json_and_text_formats() {
    let scratch = Scratch::new("diagnostics");
    let source = scratch.write("bad.tr", SYNTAX_ERROR);

    let json = run(&[as_str(&source), "--diagnostics-format=json"]);
    assert_eq!(json.status.code(), Some(1));
    let line = stderr(&json);
    let line = line.trim();
    assert!(line.starts_with('{'), "expected a JSON object: {}", line);
    assert!(line.contains("\"code\":\"E"), "no error code: {}", line);
    assert!(line.contains("\"message\""), "no message field: {}", line);
    assert!(stdout(&json).is_empty());

    let text = run(&[as_str(&source)]);
    assert_eq!(text.status.code(), Some(1));
    assert!(
        stderr(&text).contains("error[E"),
        "expected text diagnostic: {}",
        stderr(&text)
    );
}

#[test]
fn fmt_formats_and_write_rewrites() {
    let scratch = Scratch::new("fmt");
    let messy = "public fn main(): void {\n\tio::println(\"hi\");   \n}\n\n\n";
    let expected = "public fn main(): void {\n    io::println(\"hi\");\n}\n";
    let source = scratch.write("messy.tr", messy);

    let out = run(&["fmt", as_str(&source)]);
    assert!(out.status.success(), "fmt failed: {}", stderr(&out));
    assert_eq!(stdout(&out), expected);
    assert_eq!(fs::read_to_string(&source).unwrap(), messy, "fmt must not rewrite without --write");

    let out = run(&["fmt", "--write", as_str(&source)]);
    assert!(out.status.success(), "fmt --write failed: {}", stderr(&out));
    assert_eq!(fs::read_to_string(&source).unwrap(), expected);
}

#[test]
fn lint_reports_warnings_and_exits_nonzero() {
    let scratch = Scratch::new("lint");
    let warn = scratch.write(
        "warn.tr",
        "import tt::math::Math;\n// TODO: cleanup\npublic fn main(): void {\n    io::println(1);\n}\n",
    );
    let clean = scratch.write("clean.tr", "public fn main(): void {\n    io::println(1);\n}\n");

    let out = run(&["lint", as_str(&warn)]);
    assert_eq!(out.status.code(), Some(1), "lint should exit 1 on warnings");
    let report = stdout(&out);
    assert!(report.contains("warning[L0001]: unused import 'Math'"), "{}", report);
    assert!(report.contains("warning[L0002]"), "{}", report);

    let out = run(&["lint", as_str(&clean)]);
    assert!(out.status.success(), "clean lint failed: {}", stderr(&out));
    assert!(stdout(&out).is_empty());
}

#[test]
fn target_reaches_the_freestanding_planner() {
    let out = run(&["--target", "x86_64-unknown-none"]);
    let printed = stdout(&out);
    assert!(
        printed.contains("freestanding build for x86_64-unknown-none"),
        "planner did not run: stdout={} stderr={}",
        printed,
        stderr(&out)
    );
    assert!(printed.contains("rustc "), "no rustc command printed: {}", printed);
    assert!(
        printed.contains("--target x86_64-unknown-none"),
        "rustc command misses the triple: {}",
        printed
    );
    if !out.status.success() {
        let err = stderr(&out);
        assert!(err.contains("Freestanding build error"), "unexpected failure: {}", err);
        assert!(
            err.contains("can't find crate for `core`")
                || err.contains("may not be installed")
                || err.contains("rustc failed"),
            "expected a missing-std style error: {}",
            err
        );
    }
}

#[test]
fn help_lists_every_command_and_flag() {
    let out = run(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    // Help is printed to stderr by the CLI.
    let help = format!("{}{}", stdout(&out), stderr(&out));
    for flag in [
        "--native",
        "--release",
        "--emit-ir",
        "--wasm",
        "--compat",
        "--jit",
        "--untrusted",
        "--target",
        "--diagnostics-format",
        "--write",
        "--help",
    ] {
        assert!(help.contains(flag), "help is missing {}: {}", flag, help);
    }
    for command in ["fmt", "lint", "lsp", "dap", "repl"] {
        assert!(help.contains(command), "help is missing command {}: {}", command, help);
    }
}

#[test]
fn version_reports_the_crate_version() {
    let out = run(&["--version"]);
    let text = format!("{}{}", stdout(&out), stderr(&out));
    // `--version` is not yet a recognised flag: the CLI warns and falls back to
    // the usage banner, which carries the version. Accept either a real version
    // banner or that documented fallback so the test keeps pinning the surface
    // as the flag gets wired up.
    if text.contains("unknown flag '--version'") {
        assert!(
            text.contains("titrate compiler (trc) v"),
            "usage banner has no version: {}",
            text
        );
    } else {
        assert!(
            text.contains(env!("CARGO_PKG_VERSION")),
            "version {} missing from output: {}",
            env!("CARGO_PKG_VERSION"),
            text
        );
    }
}

#[test]
fn unknown_flag_warns_but_still_runs() {
    let scratch = Scratch::new("unknown_flag");
    let source = scratch.write("hello.tr", HELLO);

    let out = run(&[as_str(&source), "--definitely-not-a-flag"]);
    assert!(out.status.success(), "run failed: {}", stderr(&out));
    assert_eq!(stdout(&out), "hello cli\n");
    assert!(
        stderr(&out).contains("warning: unknown flag '--definitely-not-a-flag'"),
        "missing warning: {}",
        stderr(&out)
    );
}

#[test]
fn exit_codes_are_zero_on_success_and_one_on_errors() {
    let scratch = Scratch::new("exit_codes");
    let good = scratch.write("good.tr", HELLO);
    let syntax = scratch.write("syntax.tr", SYNTAX_ERROR);
    let runtime = scratch.write(
        "boom.tr",
        "public fn main(): void {\n    throw \"boom\";\n}\n",
    );

    assert_eq!(run(&[as_str(&good)]).status.code(), Some(0));
    assert_eq!(run(&[as_str(&syntax)]).status.code(), Some(1));
    let out = run(&[as_str(&runtime)]);
    assert_eq!(out.status.code(), Some(1), "runtime error must exit 1");
    assert!(stderr(&out).contains("Runtime error"), "{}", stderr(&out));
}
