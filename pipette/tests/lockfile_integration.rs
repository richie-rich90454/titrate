// Integration tests for the dependency lockfile and SBOM.
//
// They exercise the public pipette API against a scratch project on disk,
// including path content hashing and drift detection.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use pipette::config;
use pipette::lockfile::{self, LockStatus};
use pipette::sbom;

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

fn new_project(tag: &str) -> Project {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "pipette_it_{}_{}_{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("mylib")).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();

    fs::write(
        dir.join("Titrate.toml"),
        r#"[package]
name = "demo"
version = "0.1.0"
entry = "src/main.tr"

[dependencies]
reg = "1.2.3"
[dependencies.mylib]
path = "mylib"
"#,
    )
    .unwrap();
    fs::write(
        dir.join("mylib").join("Titrate.toml"),
        "[package]\nname = \"mylib\"\nversion = \"0.5.0\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("mylib").join("lib.tr"),
        "public fn answer(): int { return 42; }\n",
    )
    .unwrap();
    fs::write(
        dir.join("src").join("main.tr"),
        "public fn main(): void { println(\"hi\"); }\n",
    )
    .unwrap();

    Project { dir }
}

#[test]
fn lockfile_round_trip_and_drift() {
    let project = new_project("roundtrip");
    let dir = project.dir();
    let cfg = config::load_config(dir).unwrap();

    // No lockfile yet.
    assert_eq!(lockfile::check_lock(dir, &cfg).unwrap(), LockStatus::Missing);

    // `pipette lock` writes one entry per dependency, sorted.
    lockfile::lock(dir, false).unwrap();
    let lock_path = dir.join("Titrate.lock");
    assert!(lock_path.is_file());

    let lock = lockfile::read_lockfile(dir).unwrap().expect("lockfile");
    let names: Vec<&str> = lock.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["mylib", "reg"]);
    let mylib = lock.entries.iter().find(|e| e.name == "mylib").unwrap();
    assert_eq!(mylib.version, "0.5.0");
    assert_eq!(mylib.source, "path+mylib");
    assert_eq!(mylib.hash.len(), 64);

    // Now in sync.
    assert_eq!(lockfile::check_lock(dir, &cfg).unwrap(), LockStatus::UpToDate);
    assert!(lockfile::lock(dir, true).is_ok());

    // Rewriting an in-sync lockfile must not change it.
    let before = fs::read(&lock_path).unwrap();
    lockfile::lock(dir, false).unwrap();
    assert_eq!(before, fs::read(&lock_path).unwrap());

    // Editing the path dependency content is drift.
    fs::write(
        dir.join("mylib").join("lib.tr"),
        "public fn answer(): int { return 43; }\n",
    )
    .unwrap();
    match lockfile::check_lock(dir, &cfg).unwrap() {
        LockStatus::Stale(changes) => {
            assert_eq!(changes, vec!["changed mylib (content hash)".to_string()])
        }
        other => panic!("expected stale, got {:?}", other),
    }

    // `lock --check` fails while stale...
    assert!(lockfile::lock(dir, true).is_err());
    // ...and passes after re-locking.
    lockfile::lock(dir, false).unwrap();
    assert!(lockfile::lock(dir, true).is_ok());

    // Bumping a manifest version is drift too.
    fs::write(
        dir.join("Titrate.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\nreg = \"1.3.0\"\n[dependencies.mylib]\npath = \"mylib\"\n",
    )
    .unwrap();
    let cfg = config::load_config(dir).unwrap();
    match lockfile::check_lock(dir, &cfg).unwrap() {
        LockStatus::Stale(changes) => {
            assert!(changes[0].starts_with("changed reg"), "{:?}", changes)
        }
        other => panic!("expected stale, got {:?}", other),
    }

    // Dropping a dependency is drift as well.
    fs::write(
        dir.join("Titrate.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let cfg = config::load_config(dir).unwrap();
    match lockfile::check_lock(dir, &cfg).unwrap() {
        LockStatus::Stale(changes) => {
            assert!(changes.contains(&"removed mylib".to_string()), "{:?}", changes);
            assert!(changes.contains(&"removed reg".to_string()), "{:?}", changes);
        }
        other => panic!("expected stale, got {:?}", other),
    }
}

#[test]
fn sbom_is_generated_from_lockfile() {
    let project = new_project("sbom");
    let dir = project.dir();

    // Without a lockfile the SBOM command explains what to run.
    let err = sbom::sbom_json(dir).unwrap_err();
    assert!(err.contains("pipette lock"), "{}", err);

    lockfile::lock(dir, false).unwrap();

    let json = sbom::sbom_json(dir).unwrap();
    assert!(json.contains("\"bomFormat\": \"CycloneDX\""));
    assert!(json.contains("\"name\": \"demo\""));
    assert!(json.contains("\"name\": \"mylib\""));
    assert!(json.contains("\"version\": \"0.5.0\""));
    assert!(json.contains("\"name\": \"reg\""));
    assert!(json.contains("\"value\": \"path+mylib\""));
    // Every component carries a SHA-256 hash.
    assert_eq!(json.matches("\"alg\": \"SHA-256\"").count(), 2);

    // Writing to a file works too.
    let out = dir.join("build").join("sbom.cdx.json");
    sbom::sbom(dir, Some(&out)).unwrap();
    let written = fs::read_to_string(&out).unwrap();
    assert!(written.contains("\"name\": \"mylib\""));
}
