// Integration tests for `pipette build --wasm`.
//
// They exercise the public pipette API against a scratch project on disk and
// check the produced WebAssembly artifact.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use pipette::build_wasm;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Scratch project directory, removed on drop.
struct Project {
    dir: PathBuf,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Project {
    fn dir(&self) -> &Path {
        &self.dir
    }
}

fn new_project(tag: &str, entry_source: &str) -> Project {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "pipette_wasm_{}_{}_{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();

    fs::write(
        dir.join("Titrate.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nentry = \"src/main.tr\"\n",
    )
    .unwrap();
    fs::write(dir.join("src").join("main.tr"), entry_source).unwrap();

    Project { dir }
}

#[test]
fn build_wasm_produces_a_wasm_module() {
    let project = new_project("ok", "public fn main(): void { io::println(\"hi\"); }\n");

    let output = build_wasm(project.dir()).expect("wasm build should succeed");

    assert_eq!(
        output,
        project.dir().join("build").join("wasm").join("demo.wasm")
    );
    let bytes = fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"\0asm"), "missing wasm magic: {:?}", &bytes[..4.min(bytes.len())]);
    assert!(bytes.len() > 8);
}

#[test]
fn build_wasm_surfaces_compiler_errors() {
    let project = new_project("bad", "public fn main(): void { let x = ; }\n");

    let err = build_wasm(project.dir()).expect_err("invalid entry must fail");
    assert!(!err.is_empty(), "expected a compiler error message");
}
