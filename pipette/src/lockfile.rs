// Dependency lockfile (`Titrate.lock`).
//
// The lockfile pins every dependency declared in `Titrate.toml` to a version,
// a source and a content hash. `pipette lock` (re)writes it; builds only read it
// to warn about drift; `pipette lock --check` fails on drift (CI gate).
//
// Format (line oriented, TOML-shaped, parsed by hand so pipette stays
// dependency-free):
//
//   version = 1
//
//   [[package]]
//   name = "mylib"
//   version = "1.0.0"
//   source = "registry"
//   hash = "sha256:<64 hex chars>"
//
// A later `version` key bumps the format and older pipettes must reject it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{Config, Dependency};
use crate::hash::Sha256;
use crate::project;

pub const LOCKFILE_NAME: &str = "Titrate.lock";
pub const LOCKFILE_VERSION: u32 = 1;

/// One pinned dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockEntry {
    pub name: String,
    pub version: String,
    /// `registry`, `git+<url>` or `path+<relative path>`.
    pub source: String,
    /// Lowercase hex SHA-256 of the dependency content (or identity).
    pub hash: String,
}

/// The parsed lockfile, entries sorted by name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lockfile {
    pub entries: Vec<LockEntry>,
}

/// Result of comparing the on-disk lockfile with the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockStatus {
    Missing,
    UpToDate,
    /// Human-readable list of added / removed / changed entries.
    Stale(Vec<String>),
}

pub fn lockfile_path(project_dir: &Path) -> PathBuf {
    project_dir.join(LOCKFILE_NAME)
}

/// Build the lockfile a project's manifest currently implies.
///
/// Hashes are content hashes where content is available: path dependencies
/// hash their whole directory tree. Registry and git dependencies have no
/// fetched content yet, so their hash covers the declared identity
/// (name/version or url/reference).
pub fn from_config(project_dir: &Path, cfg: &Config) -> Result<Lockfile, String> {
    let mut names: Vec<&String> = cfg.dependencies.keys().collect();
    names.sort();

    let mut entries = Vec::with_capacity(names.len());
    for name in names {
        let dep = &cfg.dependencies[name];
        let (version, source, hash) = match dep {
            Dependency::Version(v) => (
                v.clone(),
                "registry".to_string(),
                crate::hash::sha256_hex(format!("registry:{}@{}", name, v).as_bytes()),
            ),
            Dependency::Git { url, reference } => {
                let reference = reference.clone().unwrap_or_else(|| "HEAD".to_string());
                (
                    reference.clone(),
                    format!("git+{}", url),
                    crate::hash::sha256_hex(format!("git:{}#{}", url, reference).as_bytes()),
                )
            }
            Dependency::Path { path } => {
                let dir = project_dir.join(path);
                // shortcut: path deps are hashed from the source tree; a package
                // artifact hash replaces this once packages are published.
                let version = project::load_config(&dir)
                    .map(|c| c.package.version)
                    .unwrap_or_else(|_| "0.0.0".to_string());
                (
                    version,
                    format!("path+{}", path.replace('\\', "/")),
                    hash_directory(&dir)?,
                )
            }
        };
        entries.push(LockEntry {
            name: name.clone(),
            version,
            source,
            hash,
        });
    }

    Ok(Lockfile { entries })
}

/// Hash a directory tree: for every file (sorted by relative path) hash
/// the normalized relative path, a NUL separator, the length and the content.
/// `build/`, `target/` and `.git/` are skipped.
fn hash_directory(root: &Path) -> Result<String, String> {
    if !root.is_dir() {
        return Err(format!("'{}' is not a directory", root.display()));
    }
    let mut files = Vec::new();
    collect_files(root, root, &mut files)?;
    files.sort();

    let mut hasher = Sha256::new();
    for relative in files {
        let full = root.join(&relative);
        let data = fs::read(&full)
            .map_err(|e| format!("Failed to read '{}': {}", full.display(), e))?;
        let rel = relative.replace('\\', "/");
        hasher.update(rel.as_bytes());
        hasher.update(&[0]);
        hasher.update(&(data.len() as u64).to_le_bytes());
        hasher.update(&data);
    }
    Ok(hasher.finalize_hex())
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read directory '{}': {}", dir.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed to read directory entry: {}", e))?;
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if matches!(file_name.as_str(), "build" | "target" | ".git") {
                continue;
            }
            collect_files(root, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| file_name);
            out.push(rel);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Serialization
// ---------------------------------------------------------------------------

impl Lockfile {
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str("# This file is generated by `pipette lock`. Do not edit it by hand.\n");
        out.push_str(&format!("version = {}\n", LOCKFILE_VERSION));
        for entry in &self.entries {
            out.push_str("\n[[package]]\n");
            out.push_str(&format!("name = \"{}\"\n", escape(&entry.name)));
            out.push_str(&format!("version = \"{}\"\n", escape(&entry.version)));
            out.push_str(&format!("source = \"{}\"\n", escape(&entry.source)));
            out.push_str(&format!("hash = \"sha256:{}\"\n", entry.hash));
        }
        out
    }

    pub fn parse(contents: &str) -> Result<Lockfile, String> {
        let mut entries: BTreeMap<String, LockEntry> = BTreeMap::new();
        let mut current: Option<PartialEntry> = None;
        let mut format_version: Option<String> = None;

        for (idx, line) in contents.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }

            if trimmed == "[[package]]" {
                flush_entry(&mut entries, &mut current)?;
                current = Some(PartialEntry::default());
                continue;
            }

            let Some(eq) = trimmed.find('=') else {
                return Err(format!(
                    "{}:{}: expected `key = value`",
                    LOCKFILE_NAME, line_no
                ));
            };
            let key = trimmed[..eq].trim();
            let value = unquote(trimmed[eq + 1..].trim()).to_string();

            match &mut current {
                None => {
                    if key == "version" {
                        format_version = Some(value);
                    }
                }
                Some(partial) => match key {
                    "name" => partial.name = Some(value),
                    "version" => partial.version = Some(value),
                    "source" => partial.source = Some(value),
                    "hash" => {
                        partial.hash = Some(
                            value
                                .strip_prefix("sha256:")
                                .unwrap_or(&value)
                                .to_string(),
                        )
                    }
                    _ => {} // Forward-compatible: ignore unknown keys.
                },
            }
        }
        flush_entry(&mut entries, &mut current)?;

        match format_version.as_deref() {
            Some(v) if v == LOCKFILE_VERSION.to_string() => {}
            Some(v) => {
                return Err(format!(
                    "{}: unsupported lockfile version '{}' (this pipette understands {})",
                    LOCKFILE_NAME, v, LOCKFILE_VERSION
                ))
            }
            None => return Err(format!("{}: missing `version` header", LOCKFILE_NAME)),
        }

        Ok(Lockfile {
            entries: entries.into_values().collect(),
        })
    }
}

#[derive(Default)]
struct PartialEntry {
    name: Option<String>,
    version: Option<String>,
    source: Option<String>,
    hash: Option<String>,
}

fn flush_entry(
    entries: &mut BTreeMap<String, LockEntry>,
    current: &mut Option<PartialEntry>,
) -> Result<(), String> {
    let Some(partial) = current.take() else {
        return Ok(());
    };
    let required = |field: Option<String>, what: &str| {
        field.ok_or_else(|| format!("{}: package entry missing `{}`", LOCKFILE_NAME, what))
    };
    let entry = LockEntry {
        name: required(partial.name, "name")?,
        version: required(partial.version, "version")?,
        source: required(partial.source, "source")?,
        hash: required(partial.hash, "hash")?,
    };
    if entries.contains_key(&entry.name) {
        return Err(format!(
            "{}: duplicate package '{}'",
            LOCKFILE_NAME, entry.name
        ));
    }
    entries.insert(entry.name.clone(), entry);
    Ok(())
}

fn unquote(value: &str) -> &str {
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

// ---------------------------------------------------------------------------
// Disk + drift
// ---------------------------------------------------------------------------

/// Read `Titrate.lock`, or `None` when it does not exist.
pub fn read_lockfile(project_dir: &Path) -> Result<Option<Lockfile>, String> {
    let path = lockfile_path(project_dir);
    match fs::read_to_string(&path) {
        Ok(contents) => Ok(Some(Lockfile::parse(&contents)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Failed to read '{}': {}", path.display(), e)),
    }
}

pub fn write_lockfile(project_dir: &Path, lockfile: &Lockfile) -> Result<PathBuf, String> {
    let path = lockfile_path(project_dir);
    fs::write(&path, lockfile.render())
        .map_err(|e| format!("Failed to write '{}': {}", path.display(), e))?;
    Ok(path)
}

/// Compare the lockfile on disk against what the manifest implies.
pub fn check_lock(project_dir: &Path, cfg: &Config) -> Result<LockStatus, String> {
    let Some(existing) = read_lockfile(project_dir)? else {
        return Ok(LockStatus::Missing);
    };
    let expected = from_config(project_dir, cfg)?;
    let changes = diff(&existing, &expected);
    if changes.is_empty() {
        Ok(LockStatus::UpToDate)
    } else {
        Ok(LockStatus::Stale(changes))
    }
}

fn diff(existing: &Lockfile, expected: &Lockfile) -> Vec<String> {
    let old: BTreeMap<&str, &LockEntry> =
        existing.entries.iter().map(|e| (e.name.as_str(), e)).collect();
    let new: BTreeMap<&str, &LockEntry> =
        expected.entries.iter().map(|e| (e.name.as_str(), e)).collect();

    let mut changes = Vec::new();
    for (name, entry) in &new {
        match old.get(name) {
            None => changes.push(format!("added {}", name)),
            Some(previous) => {
                if previous.version != entry.version || previous.source != entry.source {
                    changes.push(format!(
                        "changed {} ({} {} -> {} {})",
                        name, previous.source, previous.version, entry.source, entry.version
                    ));
                } else if previous.hash != entry.hash {
                    changes.push(format!("changed {} (content hash)", name));
                }
            }
        }
    }
    for name in old.keys() {
        if !new.contains_key(name) {
            changes.push(format!("removed {}", name));
        }
    }
    changes
}

/// Non-fatal drift check used by builds: prints a warning, never fails.
pub fn warn_if_stale(project_dir: &Path, cfg: &Config) {
    match check_lock(project_dir, cfg) {
        Ok(LockStatus::Stale(changes)) => eprintln!(
            "warning: {} is out of date ({}); run `pipette lock`",
            LOCKFILE_NAME,
            changes.join(", ")
        ),
        Ok(_) => {}
        Err(e) => eprintln!("warning: cannot check {}: {}", LOCKFILE_NAME, e),
    }
}

/// `pipette lock [--check]`.
pub fn lock(project_dir: &Path, check: bool) -> Result<(), String> {
    let cfg = project::load_config(project_dir)?;

    if check {
        return match check_lock(project_dir, &cfg)? {
            LockStatus::Missing => Err(format!(
                "{} is missing; run `pipette lock`",
                LOCKFILE_NAME
            )),
            LockStatus::Stale(changes) => Err(format!(
                "{} is out of date:\n  {}",
                LOCKFILE_NAME,
                changes.join("\n  ")
            )),
            LockStatus::UpToDate => {
                println!("{} is up to date", LOCKFILE_NAME);
                Ok(())
            }
        };
    }

    let expected = from_config(project_dir, &cfg)?;
    if read_lockfile(project_dir)?.as_ref() == Some(&expected) {
        println!("{} is up to date", LOCKFILE_NAME);
        return Ok(());
    }
    let path = write_lockfile(project_dir, &expected)?;
    println!(
        "Wrote {} ({} dependencies)",
        path.display(),
        expected.entries.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    fn entry(name: &str, version: &str, source: &str, hash: &str) -> LockEntry {
        LockEntry {
            name: name.to_string(),
            version: version.to_string(),
            source: source.to_string(),
            hash: hash.to_string(),
        }
    }

    #[test]
    fn render_parse_round_trip() {
        let lock = Lockfile {
            entries: vec![
                entry("alpha", "1.0.0", "registry", "aa11"),
                entry("beta", "v2", "git+https://example.com/beta", "bb22"),
            ],
        };
        let rendered = lock.render();
        let parsed = Lockfile::parse(&rendered).expect("parse ok");
        assert_eq!(parsed, lock);
    }

    #[test]
    fn parse_rejects_unsupported_version() {
        let err = Lockfile::parse("version = 99\n").unwrap_err();
        assert!(err.contains("unsupported lockfile version"), "{}", err);
    }

    #[test]
    fn parse_rejects_entry_missing_hash() {
        let text = "version = 1\n\n[[package]]\nname = \"x\"\nversion = \"1\"\nsource = \"registry\"\n";
        let err = Lockfile::parse(text).unwrap_err();
        assert!(err.contains("missing `hash`"), "{}", err);
    }

    #[test]
    fn parse_rejects_duplicate_package() {
        let text = "version = 1\n\n[[package]]\nname = \"x\"\nversion = \"1\"\nsource = \"registry\"\nhash = \"sha256:00\"\n\n[[package]]\nname = \"x\"\nversion = \"1\"\nsource = \"registry\"\nhash = \"sha256:00\"\n";
        let err = Lockfile::parse(text).unwrap_err();
        assert!(err.contains("duplicate package"), "{}", err);
    }

    #[test]
    fn diff_reports_added_removed_changed() {
        let old = Lockfile {
            entries: vec![
                entry("keep", "1.0.0", "registry", "aa"),
                entry("gone", "1.0.0", "registry", "bb"),
                entry("bump", "1.0.0", "registry", "cc"),
            ],
        };
        let new = Lockfile {
            entries: vec![
                entry("keep", "1.0.0", "registry", "aa"),
                entry("bump", "1.1.0", "registry", "dd"),
                entry("fresh", "0.1.0", "registry", "ee"),
            ],
        };
        let changes = diff(&old, &new);
        assert!(changes.iter().any(|c| c == "added fresh"), "{:?}", changes);
        assert!(changes.iter().any(|c| c == "removed gone"), "{:?}", changes);
        assert!(
            changes.iter().any(|c| c.starts_with("changed bump")),
            "{:?}",
            changes
        );
    }

    #[test]
    fn diff_detects_content_hash_change() {
        let old = Lockfile {
            entries: vec![entry("a", "1.0.0", "path+../a", "aa")],
        };
        let new = Lockfile {
            entries: vec![entry("a", "1.0.0", "path+../a", "zz")],
        };
        assert_eq!(diff(&old, &new), vec!["changed a (content hash)".to_string()]);
    }

    #[test]
    fn from_config_pins_each_dependency() {
        let dir = unique_temp_dir("from_config");
        fs::create_dir_all(&dir).unwrap();
        let dep_dir = dir.join("mylib");
        fs::create_dir_all(&dep_dir).unwrap();
        fs::write(
            dep_dir.join("Titrate.toml"),
            "[package]\nname = \"mylib\"\nversion = \"2.3.4\"\n",
        )
        .unwrap();
        fs::write(dep_dir.join("lib.tr"), "public fn f(): int { return 1; }\n").unwrap();

        let cfg_text = r#"[package]
name = "demo"
version = "0.1.0"

[dependencies]
reg = "1.2.3"
[dependencies.gitdep]
git = "https://example.com/gitdep"
tag = "v0.9"
[dependencies.pathdep]
path = "mylib"
"#;
        fs::write(dir.join("Titrate.toml"), cfg_text).unwrap();
        let cfg = config::load_config(&dir).unwrap();

        let lock = from_config(&dir, &cfg).unwrap();
        let names: Vec<&str> = lock.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["gitdep", "pathdep", "reg"]);

        let pathdep = lock.entries.iter().find(|e| e.name == "pathdep").unwrap();
        assert_eq!(pathdep.version, "2.3.4");
        assert_eq!(pathdep.source, "path+mylib");
        assert_eq!(pathdep.hash.len(), 64);

        let gitdep = lock.entries.iter().find(|e| e.name == "gitdep").unwrap();
        assert_eq!(gitdep.version, "v0.9");
        assert_eq!(gitdep.source, "git+https://example.com/gitdep");

        let reg = lock.entries.iter().find(|e| e.name == "reg").unwrap();
        assert_eq!(reg.version, "1.2.3");
        assert_eq!(reg.source, "registry");

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn path_content_change_is_drift() {
        let dir = unique_temp_dir("drift");
        fs::create_dir_all(dir.join("dep")).unwrap();
        fs::write(dir.join("dep").join("a.tr"), "fn a(): int { return 1; }\n").unwrap();
        fs::write(
            dir.join("Titrate.toml"),
            "[package]\nname = \"demo\"\n\n[dependencies.dep]\npath = \"dep\"\n",
        )
        .unwrap();

        let cfg = config::load_config(&dir).unwrap();
        assert_eq!(check_lock(&dir, &cfg).unwrap(), LockStatus::Missing);

        lock(&dir, false).unwrap();
        assert_eq!(check_lock(&dir, &cfg).unwrap(), LockStatus::UpToDate);

        fs::write(dir.join("dep").join("a.tr"), "fn a(): int { return 2; }\n").unwrap();
        match check_lock(&dir, &cfg).unwrap() {
            LockStatus::Stale(changes) => {
                assert_eq!(changes, vec!["changed dep (content hash)".to_string()])
            }
            other => panic!("expected stale, got {:?}", other),
        }

        fs::remove_dir_all(&dir).ok();
    }

    /// Unique scratch directory; no external tempdir dependency.
    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "pipette_lock_{}_{}_{}",
            tag,
            std::process::id(),
            nanos
        ))
    }
}
