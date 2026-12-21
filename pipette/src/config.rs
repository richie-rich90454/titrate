// Titrate.toml manifest parsing for pipette
// Precision in every step – richie-rich90454, 2026

use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// A dependency specification.
#[derive(Debug, Clone, PartialEq)]
pub enum Dependency {
    /// A version-based dependency: package name and version string.
    Version(String),
    /// A git-based dependency: URL plus an optional tag, branch or revision.
    Git {
        url: String,
        reference: Option<String>,
    },
    /// A local path dependency: path to the package directory.
    Path { path: String },
}

impl Dependency {
    /// Returns the version string if this is a version dependency.
    pub fn version(&self) -> Option<&str> {
        match self {
            Dependency::Version(v) => Some(v),
            Dependency::Git { .. } | Dependency::Path { .. } => None,
        }
    }

    /// Returns the git URL if this is a git dependency.
    pub fn git_url(&self) -> Option<&str> {
        match self {
            Dependency::Git { url, .. } => Some(url),
            Dependency::Version(_) | Dependency::Path { .. } => None,
        }
    }

    /// Returns the git tag/branch/revision if one was declared.
    pub fn git_reference(&self) -> Option<&str> {
        match self {
            Dependency::Git { reference, .. } => reference.as_deref(),
            Dependency::Version(_) | Dependency::Path { .. } => None,
        }
    }

    /// Returns the local path if this is a path dependency.
    pub fn path(&self) -> Option<&str> {
        match self {
            Dependency::Path { path } => Some(path),
            Dependency::Version(_) | Dependency::Git { .. } => None,
        }
    }
}

impl std::fmt::Display for Dependency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Dependency::Version(v) => write!(f, "\"{}\"", v),
            Dependency::Git {
                url,
                reference: Some(r),
            } => write!(f, "{{ git = \"{}\", tag = \"{}\" }}", url, r),
            Dependency::Git {
                url,
                reference: None,
            } => write!(f, "{{ git = \"{}\" }}", url),
            Dependency::Path { path } => write!(f, "{{ path = \"{}\" }}", path),
        }
    }
}

/// The parsed project manifest.
#[derive(Debug, Clone)]
pub struct Config {
    pub package: PackageInfo,
    pub dependencies: HashMap<String, Dependency>,
    pub native: Option<NativeConfig>,
}

/// Package metadata from the `[package]` section.
#[derive(Debug, Clone)]
pub struct PackageInfo {
    pub name: String,
    pub version: String,
    pub entry: String,
}

/// Native build configuration from the `[native]` section.
///
/// Both fields are optional within the section: if `[native]` is present
/// but a field is omitted, that field defaults to an empty `Vec`.
#[derive(Debug, Clone)]
pub struct NativeConfig {
    pub link_libs: Vec<String>,
    pub link_args: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            package: PackageInfo {
                name: String::new(),
                version: "0.1.0".to_string(),
                entry: "src/main.tr".to_string(),
            },
            dependencies: HashMap::new(),
            native: None,
        }
    }
}

/// Parse a Titrate.toml file from disk.
pub fn load_config(dir: &Path) -> Result<Config, String> {
    let toml_path = dir.join("Titrate.toml");
    let contents = fs::read_to_string(&toml_path)
        .map_err(|e| format!("Failed to read {}: {}", toml_path.display(), e))?;
    parse_toml(&contents)
}

/// Parse a TOML array of strings (e.g. `["ssl", "crypto"]`) into a `Vec<String>`.
///
/// Each element has its surrounding double quotes stripped. Returns an empty
/// `Vec` for `[]`, whitespace-only contents, or any value not wrapped in `[...]`.
/// Commas inside quoted strings are preserved (e.g. `["-Wl,-rpath=."]` yields a
/// single element `-Wl,-rpath=.`).
fn parse_string_array(value: &str) -> Vec<String> {
    let trimmed = value.trim();
    if !(trimmed.starts_with('[') && trimmed.ends_with(']')) {
        return Vec::new();
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    if inner.trim().is_empty() {
        return Vec::new();
    }

    // Walk the inner content, splitting on commas that are NOT inside a
    // double-quoted string. This correctly handles values like
    // `["-Wl,-rpath=.", "ssl"]` where a quoted element contains a comma.
    let mut result: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_quote = false;
    for ch in inner.chars() {
        match ch {
            '"' => {
                in_quote = !in_quote;
                // Drop the quote characters themselves.
            }
            ',' if !in_quote => {
                let element = current.trim().to_string();
                if !element.is_empty() {
                    result.push(element);
                }
                current.clear();
            }
            c => current.push(c),
        }
    }
    let last = current.trim().to_string();
    if !last.is_empty() {
        result.push(last);
    }
    result
}

/// Minimal TOML parser – handles the flat structure we need,
/// plus nested `[dependencies.name]` sections for git/path deps.
fn parse_toml(contents: &str) -> Result<Config, String> {
    let mut config = Config::default();
    let mut current_section = String::new();

    // Accumulates keys of the current [dependencies.name] section until the
    // next section header (or EOF) decides which kind of dependency it is.
    let mut pending: Option<PendingDep> = None;

    for line in contents.lines() {
        let trimmed = line.trim();

        // Skip empty lines and comments
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        // Section header like [package] or [dependencies] or [dependencies.name]
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            flush_pending(&mut config, &mut pending);

            current_section = trimmed[1..trimmed.len() - 1].trim().to_string();

            // Check for nested dependency section like [dependencies.mylib]
            if let Some(stripped) = current_section.strip_prefix("dependencies.") {
                pending = Some(PendingDep {
                    name: stripped.trim().to_string(),
                    ..PendingDep::default()
                });
            }

            // Initialize [native] config when entering the section. Fields
            // default to empty Vecs; individual keys fill them in below.
            if current_section == "native" && config.native.is_none() {
                config.native = Some(NativeConfig {
                    link_libs: Vec::new(),
                    link_args: Vec::new(),
                });
            }
            continue;
        }

        // Key = "value" or Key = value
        if let Some(eq_pos) = trimmed.find('=') {
            let key = trimmed[..eq_pos].trim().to_string();
            let value = trimmed[eq_pos + 1..].trim().to_string();

            // Strip quotes from string values
            let value = if value.starts_with('"') && value.ends_with('"') && value.len() >= 2 {
                value[1..value.len() - 1].to_string()
            } else {
                value
            };

            match current_section.as_str() {
                "package" => match key.as_str() {
                    "name" => config.package.name = value,
                    "version" => config.package.version = value,
                    "entry" => config.package.entry = value,
                    _ => {} // Ignore unknown keys
                },
                "dependencies" => {
                    // Simple version dependency: mylib = "1.0.0"
                    if !value.is_empty() {
                        config.dependencies.insert(key, Dependency::Version(value));
                    }
                }
                "native" => {
                    if let Some(ref mut native) = config.native {
                        match key.as_str() {
                            "link_libs" => native.link_libs = parse_string_array(&value),
                            "link_args" => native.link_args = parse_string_array(&value),
                            _ => {} // Ignore unknown keys
                        }
                    }
                }
                _ => {
                    // Handle nested [dependencies.name] section
                    if let Some(ref mut dep) = pending {
                        match key.as_str() {
                            "version" => dep.version = Some(value),
                            "git" => dep.git = Some(value),
                            "path" => dep.path = Some(value),
                            "tag" | "branch" | "rev" => dep.reference = Some(value),
                            _ => {} // Ignore unknown keys
                        }
                    }
                }
            }
        }
    }

    flush_pending(&mut config, &mut pending);

    if config.package.name.is_empty() {
        return Err("Titrate.toml missing [package] name".to_string());
    }

    Ok(config)
}

/// Intermediate state for a `[dependencies.name]` section.
#[derive(Default)]
struct PendingDep {
    name: String,
    version: Option<String>,
    git: Option<String>,
    reference: Option<String>,
    path: Option<String>,
}

fn flush_pending(config: &mut Config, pending: &mut Option<PendingDep>) {
    let Some(dep) = pending.take() else { return };
    if dep.name.is_empty() {
        return;
    }
    let value = if let Some(path) = dep.path {
        Dependency::Path { path }
    } else if let Some(url) = dep.git {
        Dependency::Git {
            url,
            reference: dep.reference,
        }
    } else if let Some(version) = dep.version {
        Dependency::Version(version)
    } else {
        return;
    };
    config.dependencies.insert(dep.name, value);
}

/// Generate the default Titrate.toml content for a new project.
pub fn default_toml(name: &str) -> String {
    format!(
        r#"[package]
name = "{}"
version = "0.1.0"
entry = "src/main.tr"

[dependencies]
# No dependencies yet
"#,
        name
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_pkg(cfg: &Config, name: &str, version: &str, entry: &str) {
        assert_eq!(cfg.package.name, name);
        assert_eq!(cfg.package.version, version);
        assert_eq!(cfg.package.entry, entry);
    }

    #[test]
    fn parses_full_native_section() {
        let toml = r#"[package]
name = "demo"
version = "0.2.0"
entry = "src/main.tr"

[native]
link_libs = ["ssl", "crypto"]
link_args = ["-L/opt/lib", "-Wl,-rpath=."]
"#;
        let cfg = parse_toml(toml).expect("parse ok");
        assert_pkg(&cfg, "demo", "0.2.0", "src/main.tr");
        let native = cfg.native.expect("native section present");
        assert_eq!(native.link_libs, vec!["ssl".to_string(), "crypto".to_string()]);
        assert_eq!(
            native.link_args,
            vec!["-L/opt/lib".to_string(), "-Wl,-rpath=.".to_string()]
        );
    }

    #[test]
    fn parses_native_section_with_only_link_libs() {
        let toml = r#"[package]
name = "demo"

[native]
link_libs = ["m"]
"#;
        let cfg = parse_toml(toml).expect("parse ok");
        let native = cfg.native.expect("native section present");
        assert_eq!(native.link_libs, vec!["m".to_string()]);
        assert!(native.link_args.is_empty(), "link_args defaults to empty");
    }

    #[test]
    fn parses_native_section_with_only_link_args() {
        let toml = r#"[package]
name = "demo"

[native]
link_args = ["-framework", "OpenGL"]
"#;
        let cfg = parse_toml(toml).expect("parse ok");
        let native = cfg.native.expect("native section present");
        assert!(native.link_libs.is_empty(), "link_libs defaults to empty");
        assert_eq!(
            native.link_args,
            vec!["-framework".to_string(), "OpenGL".to_string()]
        );
    }

    #[test]
    fn parses_empty_native_section() {
        let toml = r#"[package]
name = "demo"

[native]
"#;
        let cfg = parse_toml(toml).expect("parse ok");
        let native = cfg.native.expect("native section present");
        assert!(native.link_libs.is_empty());
        assert!(native.link_args.is_empty());
    }

    #[test]
    fn parses_config_without_native_section() {
        let toml = r#"[package]
name = "demo"
version = "0.1.0"
entry = "src/main.tr"

[dependencies]
"#;
        let cfg = parse_toml(toml).expect("parse ok");
        assert!(cfg.native.is_none(), "native must be None when section absent");
    }

    #[test]
    fn parses_empty_array_values() {
        let toml = r#"[package]
name = "demo"

[native]
link_libs = []
link_args = []
"#;
        let cfg = parse_toml(toml).expect("parse ok");
        let native = cfg.native.expect("native section present");
        assert!(native.link_libs.is_empty());
        assert!(native.link_args.is_empty());
    }

    #[test]
    fn parses_path_dependency() {
        let toml = r#"[package]
name = "demo"

[dependencies]
[dependencies.mylib]
path = "../mylib"
"#;
        let cfg = parse_toml(toml).expect("parse ok");
        assert_eq!(
            cfg.dependencies.get("mylib"),
            Some(&Dependency::Path {
                path: "../mylib".to_string()
            })
        );
    }

    #[test]
    fn parses_git_dependency_with_reference() {
        let toml = r#"[package]
name = "demo"

[dependencies]
[dependencies.serde]
git = "https://github.com/example/titrate-serde"
tag = "v0.3.0"
"#;
        let cfg = parse_toml(toml).expect("parse ok");
        let dep = cfg.dependencies.get("serde").expect("serde dependency");
        assert_eq!(
            dep.git_url(),
            Some("https://github.com/example/titrate-serde")
        );
        assert_eq!(dep.git_reference(), Some("v0.3.0"));
    }

    #[test]
    fn parses_nested_version_dependency() {
        let toml = r#"[package]
name = "demo"

[dependencies.mylib]
version = "1.2.3"
"#;
        let cfg = parse_toml(toml).expect("parse ok");
        assert_eq!(
            cfg.dependencies.get("mylib"),
            Some(&Dependency::Version("1.2.3".to_string()))
        );
    }
}
