//! End-to-end regressions for class objects carried inside a Variant across the
//! native ABI. Each case runs on the bytecode VM and on the LLVM native backend
//! and requires identical output: an object that loses its identity reads a
//! field as 0 or comes back as an empty Variant.
//!
//! The native leg checks for LLVM dev files and a `titrate_native` library at
//! runtime and skips with a warning when either is absent.

mod native_capability;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("trc lives inside the workspace")
        .to_path_buf()
}

fn trc_binary() -> PathBuf {
    let exe = if cfg!(windows) { "trc.exe" } else { "trc" };
    for profile in &["debug", "release"] {
        let path = workspace_root().join("target").join(profile).join(exe);
        if path.is_file() {
            return path;
        }
    }
    panic!("trc binary not found; run `cargo build -p trc` first");
}

fn scratch(name: &str) -> PathBuf {
    let dir = workspace_root().join("target").join(name);
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn normalize(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n")
}

fn run_trc(dir: &Path, stem: &str, source: &str, native_args: &[&str]) -> (i32, String, String) {
    let src_path = dir.join(format!("{}.tr", stem));
    fs::write(&src_path, source).expect("write source");
    let out = Command::new(trc_binary())
        .args(native_args)
        .arg(&src_path)
        .current_dir(dir)
        .output()
        .expect("invoke trc");
    (
        out.status.code().unwrap_or(-1),
        normalize(&out.stdout),
        normalize(&out.stderr),
    )
}

fn vm_stdout(dir: &Path, stem: &str, source: &str) -> String {
    let (code, stdout, stderr) = run_trc(dir, stem, source, &[]);
    assert_eq!(code, 0, "VM failed\nstdout: {}\nstderr: {}", stdout, stderr);
    stdout.trim_end().to_string()
}

/// Compile and run natively. Returns `None` when the toolchain or runtime
/// library is unavailable, so the caller can skip.
fn native_stdout(dir: &Path, stem: &str, source: &str) -> Option<String> {
    use native_capability::LibProfile;
    let native_args: &[&str] = if native_capability::native_ready(LibProfile::Release) {
        &["--native", "--release"]
    } else if native_capability::native_ready(LibProfile::Debug) {
        &["--native"]
    } else {
        return None;
    };
    let (code, stdout, stderr) = run_trc(dir, stem, source, native_args);
    assert_eq!(
        code, 0,
        "native compile failed\nstdout: {}\nstderr: {}",
        stdout, stderr
    );
    let exe = dir.join(if cfg!(windows) {
        format!("{}_native.exe", stem)
    } else {
        format!("{}_native", stem)
    });
    assert!(exe.is_file(), "native binary missing at {}", exe.display());
    let run = Command::new(&exe)
        .current_dir(dir)
        .output()
        .expect("run native binary");
    let _ = fs::remove_file(&exe);
    let _ = fs::remove_file(dir.join(format!("{}.tr", stem)));
    assert!(
        run.status.success(),
        "native binary exited {:?}\nstdout: {}\nstderr: {}",
        run.status.code(),
        normalize(&run.stdout),
        normalize(&run.stderr)
    );
    Some(normalize(&run.stdout).trim_end().to_string())
}

/// A class object stored in `HashMap<string, Variant>`, re-stored as a Variant,
/// and a task result: all must keep their instance across the ABI.
#[test]
fn object_variants_keep_identity_on_both_backends() {
    let source = r#"
import tt::util::HashMap;
import tt::lang::Variant;
import tt::lang::Integer;
import tt::concurrent::Asyncio;

public class Point {
    public int x;
    public fn init(x: int) {
        this.x = x;
    }
    public fn xOf(): int {
        return this.x;
    }
}

public fn main(): void {
    let m: HashMap<string, Variant> = new HashMap<string, Variant>();
    m.put("p", new Point(42));
    let got: Variant = m.get("p");
    io::println("map=" + Integer.toString(got.xOf()));

    let m2: HashMap<string, Variant> = new HashMap<string, Variant>();
    m2.put("q", got);
    let again: Variant = m2.get("q");
    io::println("map2=" + Integer.toString(again.xOf()));

    let p: Point = new Point(7);
    let f = toThread(fn(): Point { return p; });
    let joined: Variant = f.get();
    io::println("task=" + Integer.toString(joined.xOf()));
}
"#;
    let dir = scratch("rns_variant_object_identity");
    let vm = vm_stdout(&dir, "variant_object", source);
    assert_eq!(vm, "map=42\nmap2=42\ntask=7", "VM output: {}", vm);
    if let Some(native) = native_stdout(&dir, "variant_object", source) {
        assert_eq!(native, vm, "native output diverged from the VM");
    }
}
