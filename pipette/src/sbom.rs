// CycloneDX-lite SBOM generation (`pipette sbom`).
//
// Produces a minimal CycloneDX 1.5 JSON document from the lockfile: the root
// package as `metadata.component` and every locked dependency as a component
// with name, version and SHA-256 hash. JSON is hand-written to stay
// dependency-free.

use std::fs;
use std::path::Path;

use crate::config::Config;
use crate::lockfile::{self, Lockfile};
use crate::project;

/// `pipette sbom [-o <file>]`: print the SBOM to stdout or write it to a file.
pub fn sbom(project_dir: &Path, output: Option<&Path>) -> Result<(), String> {
    let json = sbom_json(project_dir)?;
    match output {
        Some(path) => {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| {
                        format!("Failed to create '{}': {}", parent.display(), e)
                    })?;
                }
            }
            fs::write(path, format!("{}\n", json))
                .map_err(|e| format!("Failed to write '{}': {}", path.display(), e))?;
            println!("Wrote SBOM to {}", path.display());
        }
        None => println!("{}", json),
    }
    Ok(())
}

/// Build the SBOM JSON for a project, reading its lockfile.
pub fn sbom_json(project_dir: &Path) -> Result<String, String> {
    let cfg = project::load_config(project_dir)?;
    let lock = lockfile::read_lockfile(project_dir)?.ok_or_else(|| {
        format!(
            "no {} found; run `pipette lock` first",
            lockfile::LOCKFILE_NAME
        )
    })?;
    Ok(render_sbom(&cfg, &lock))
}

/// Render a CycloneDX-lite SBOM from a manifest and lockfile.
pub fn render_sbom(cfg: &Config, lock: &Lockfile) -> String {
    let mut components = Vec::new();
    for entry in &lock.entries {
        components.push(format!(
            "    {{\n      \"type\": \"library\",\n      \"name\": \"{}\",\n      \"version\": \"{}\",\n      \"hashes\": [\n        {{ \"alg\": \"SHA-256\", \"content\": \"{}\" }}\n      ],\n      \"properties\": [\n        {{ \"name\": \"titrate:source\", \"value\": \"{}\" }}\n      ]\n    }}",
            escape(&entry.name),
            escape(&entry.version),
            escape(&entry.hash),
            escape(&entry.source),
        ));
    }

    let components_json = if components.is_empty() {
        "  \"components\": []".to_string()
    } else {
        format!("  \"components\": [\n{}\n  ]", components.join(",\n"))
    };

    format!(
        "{{\n  \"bomFormat\": \"CycloneDX\",\n  \"specVersion\": \"1.5\",\n  \"version\": 1,\n  \"metadata\": {{\n    \"tools\": [\n      {{ \"vendor\": \"Titrate\", \"name\": \"pipette\", \"version\": \"{}\" }}\n    ],\n    \"component\": {{\n      \"type\": \"application\",\n      \"name\": \"{}\",\n      \"version\": \"{}\"\n    }}\n  }},\n{}\n}}",
        env!("CARGO_PKG_VERSION"),
        escape(&cfg.package.name),
        escape(&cfg.package.version),
        components_json,
    )
}

/// Escape a string for embedding in a JSON string literal.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::lockfile::{LockEntry, Lockfile};

    fn demo_config() -> Config {
        let mut cfg = Config::default();
        cfg.package.name = "demo".to_string();
        cfg.package.version = "0.2.0".to_string();
        cfg
    }

    #[test]
    fn sbom_contains_root_and_components() {
        let lock = Lockfile {
            entries: vec![
                LockEntry {
                    name: "alpha".to_string(),
                    version: "1.0.0".to_string(),
                    source: "registry".to_string(),
                    hash: "aa".to_string(),
                },
                LockEntry {
                    name: "beta".to_string(),
                    version: "v2".to_string(),
                    source: "git+https://example.com/beta".to_string(),
                    hash: "bb".to_string(),
                },
            ],
        };
        let json = render_sbom(&demo_config(), &lock);
        assert!(json.contains("\"bomFormat\": \"CycloneDX\""));
        assert!(json.contains("\"name\": \"demo\""));
        assert!(json.contains("\"version\": \"0.2.0\""));
        assert!(json.contains("\"name\": \"alpha\""));
        assert!(json.contains("\"alg\": \"SHA-256\", \"content\": \"aa\""));
        assert!(json.contains("\"value\": \"git+https://example.com/beta\""));
    }

    #[test]
    fn sbom_with_no_dependencies_has_empty_array() {
        let json = render_sbom(&demo_config(), &Lockfile::default());
        assert!(json.contains("\"components\": []"), "{}", json);
    }

    #[test]
    fn escape_handles_quotes_and_backslashes() {
        assert_eq!(escape("a\"b\\c"), "a\\\"b\\\\c");
    }
}
