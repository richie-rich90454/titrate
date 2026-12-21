//! Canonical, symlink-safe path confinement.
//!
//! A requested path is interpreted relative to the sandbox root (absolute
//! prefixes are dropped), `.`/`..` are normalized lexically, and the result is
//! canonicalized so that symlinks are resolved before the containment check.
//! Both lexical escapes and symlink escapes are rejected.

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Why a path could not be confined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathEscape {
    /// The sandbox root does not exist or cannot be canonicalized.
    InvalidRoot,
    /// The request climbed above its own root before joining the sandbox.
    ParentTraversal,
    /// The joined path could not be resolved.
    Unresolved(PathBuf),
    /// A component names a Windows device or an alternate data stream.
    ReservedComponent(OsString),
    /// The canonical path resolved outside the sandbox root.
    OutsideRoot {
        canonical: PathBuf,
        root: PathBuf,
    },
}

impl fmt::Display for PathEscape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathEscape::InvalidRoot => write!(f, "sandbox root does not exist"),
            PathEscape::ParentTraversal => write!(f, "path escapes its own root via '..'"),
            PathEscape::Unresolved(path) => {
                write!(f, "path could not be resolved: {}", path.display())
            }
            PathEscape::ReservedComponent(name) => write!(
                f,
                "path component '{}' is a reserved device name or stream",
                name.to_string_lossy()
            ),
            PathEscape::OutsideRoot { canonical, root } => write!(
                f,
                "path '{}' resolves outside sandbox root '{}'",
                canonical.display(),
                root.display()
            ),
        }
    }
}

impl std::error::Error for PathEscape {}

/// Resolve `requested` inside `root`, rejecting any escape.
///
/// The returned path is canonical for existing entries; for a not-yet-created
/// leaf, the nearest existing ancestor is canonicalized and the missing suffix
/// is appended, which keeps writes inside the sandbox.
pub fn confine_path(root: &Path, requested: &Path) -> Result<PathBuf, PathEscape> {
    let root_real = std::fs::canonicalize(root).map_err(|_| PathEscape::InvalidRoot)?;
    let relative = normalize_relative(requested)?;
    let candidate = root_real.join(relative);
    let canonical = canonicalize_with_missing(&candidate)
        .map_err(|_| PathEscape::Unresolved(candidate.clone()))?;
    if canonical.starts_with(&root_real) {
        Ok(canonical)
    } else {
        Err(PathEscape::OutsideRoot {
            canonical,
            root: root_real,
        })
    }
}

/// Confine a path that has already been resolved against the sandbox's
/// working directory.
///
/// Unlike [`confine_path`], the path is not re-rooted: after canonicalization
/// it must already sit inside `root`. Use this when the caller has joined a
/// working directory onto the request and only containment remains to check.
pub fn confine_resolved(root: &Path, resolved: &Path) -> Result<PathBuf, PathEscape> {
    let root_real = std::fs::canonicalize(root).map_err(|_| PathEscape::InvalidRoot)?;
    let canonical = canonicalize_with_missing(resolved)
        .map_err(|_| PathEscape::Unresolved(resolved.to_path_buf()))?;
    if canonical.starts_with(&root_real) {
        // Canonicalization can keep device names ("CON", "NUL.") as ordinary
        // components while the OS still resolves them to a device, so the
        // part below the root is checked here too.
        if let Ok(rest) = canonical.strip_prefix(&root_real) {
            for component in rest.components() {
                if let Component::Normal(segment) = component {
                    check_portable_component(segment)?;
                }
            }
        }
        Ok(canonical)
    } else {
        Err(PathEscape::OutsideRoot {
            canonical,
            root: root_real,
        })
    }
}

/// Drop drive/root prefixes and fold `.`/`..` lexically. A `..` that would pop
/// past the first segment is an escape rather than something to pass through
/// to the filesystem.
fn normalize_relative(requested: &Path) -> Result<PathBuf, PathEscape> {
    let mut parts: Vec<OsString> = Vec::new();
    for component in requested.components() {
        match component {
            Component::Prefix(_) | Component::RootDir | Component::CurDir => {}
            Component::ParentDir => {
                if parts.pop().is_none() {
                    return Err(PathEscape::ParentTraversal);
                }
            }
            Component::Normal(segment) => {
                check_portable_component(segment)?;
                parts.push(segment.to_os_string());
            }
        }
    }
    let mut normalized = PathBuf::new();
    for part in parts {
        normalized.push(part);
    }
    Ok(normalized)
}

/// Windows resolves device names in every directory and `:` opens an
/// alternate data stream, so those components never mean "a file under the
/// sandbox root". Other platforms have no such names.
#[cfg(windows)]
fn check_portable_component(segment: &std::ffi::OsStr) -> Result<(), PathEscape> {
    let text = segment.to_string_lossy();
    // Win32 strips trailing spaces and dots from every component before it
    // resolves a name, so "CON ", "NUL." and "COM1 .txt" still name devices.
    let trimmed = text.trim_end_matches([' ', '.']);
    let reserved = trimmed.contains(':') || {
        let stem = trimmed
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || (stem.starts_with("COM") || stem.starts_with("LPT"))
                && is_device_number(&stem[3..])
    };
    if reserved {
        Err(PathEscape::ReservedComponent(segment.to_os_string()))
    } else {
        Ok(())
    }
}

/// One digit after COM/LPT names a device: COM1..COM9 and the superscript
/// forms (COM¹..COM³) that Win32 also reserves. COM10 is an ordinary name.
#[cfg(windows)]
fn is_device_number(rest: &str) -> bool {
    let mut chars = rest.chars();
    matches!(
        (chars.next(), chars.next()),
        (Some(c), None) if c.is_ascii_digit() || matches!(c, '¹' | '²' | '³')
    )
}

#[cfg(not(windows))]
fn check_portable_component(_segment: &std::ffi::OsStr) -> Result<(), PathEscape> {
    Ok(())
}

/// Canonicalize a path whose leaf (or trailing components) may not exist yet.
fn canonicalize_with_missing(path: &Path) -> io::Result<PathBuf> {
    match std::fs::canonicalize(path) {
        Ok(canonical) => Ok(canonical),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let parent = match path.parent() {
                Some(parent) if parent != path => parent,
                _ => return Err(err),
            };
            let mut resolved = canonicalize_with_missing(parent)?;
            match path.file_name() {
                Some(name) => {
                    resolved.push(name);
                    Ok(resolved)
                }
                None => Err(err),
            }
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn device_names_and_streams_are_rejected() {
        let root = std::env::temp_dir();
        for bad in [
            "CON", "con.txt", "NUL", "COM1", "lpt9.log", "file.txt:stream", "CON ", "NUL.",
            "COM1 ", "con .txt", "CONIN$ ", "COM¹",
        ] {
            assert!(
                matches!(confine_path(&root, Path::new(bad)), Err(PathEscape::ReservedComponent(_))),
                "{} must be rejected",
                bad
            );
        }
        assert!(confine_path(&root, Path::new("console.txt")).is_ok());
        assert!(confine_path(&root, Path::new("com10")).is_ok());
    }

    #[test]
    fn parent_traversal_is_rejected() {
        let root = std::env::temp_dir();
        assert_eq!(
            confine_path(&root, Path::new("../escape")).unwrap_err(),
            PathEscape::ParentTraversal
        );
    }
}

