//! Read-only lint pass for Titrate source.
//!
//! The lint pass runs the real lexer and parser through the crate's public API
//! and then performs two cheap textual checks on the raw source:
//!
//! * `L0001` – an import whose last path segment never appears later in the file,
//! * `L0002` – a `TODO`/`FIXME` marker inside a comment.

use crate::{ast, lexer, parser};

/// Lint `source`, returning formatted `warning[...]` lines.
///
/// Returns an empty vector when the source cannot be lexed or parsed: lint is
/// advisory and never reports syntax errors (the compiler does that).
pub fn lint_source(source: &str) -> Vec<String> {
    let tokens = match lexer::tokenize(source) {
        Ok(tokens) => tokens,
        Err(_) => return Vec::new(),
    };
    let program = match parser::parse(tokens) {
        Ok(program) => program,
        Err(_) => return Vec::new(),
    };

    let mut diagnostics = Vec::new();
    diagnostics.extend(unused_imports(source, &program));
    diagnostics.extend(todo_markers(source));
    diagnostics
}

/// Report imports whose last path segment is never referenced after the
/// import line.
fn unused_imports(source: &str, program: &ast::Program) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut warnings = Vec::new();
    for import in &program.imports {
        let name = match import.path.last() {
            Some(name) => name,
            None => continue,
        };
        // `span.line` is 1-based; skipping that many entries starts on the line
        // after the import declaration.
        let used = lines
            .iter()
            .skip(import.span.line as usize)
            .any(|line| contains_word(line, name));
        if !used {
            warnings.push(format!("warning[L0001]: unused import '{}'", name));
        }
    }
    warnings
}

/// Report `TODO`/`FIXME` markers that appear inside comments.
fn todo_markers(source: &str) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut in_block_comment = false;
    for (index, line) in source.lines().enumerate() {
        let comment = comment_text(line, &mut in_block_comment);
        if let Some(marker) = find_marker(&comment) {
            warnings.push(format!(
                "warning[L0002]: {} marker at line {}",
                marker,
                index + 1
            ));
        }
    }
    warnings
}

/// Return the comment portion of `line`, updating block-comment state.
///
/// shortcut: `//` and `/*` inside string or char literals are treated as
/// comments; upgrade to a lexer-aware scan if linting string-heavy files.
fn comment_text(line: &str, in_block_comment: &mut bool) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if *in_block_comment {
            if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '/' {
                *in_block_comment = false;
                i += 2;
            } else {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if chars[i] == '/' && i + 1 < chars.len() {
            match chars[i + 1] {
                '/' => {
                    for ch in &chars[i + 2..] {
                        out.push(*ch);
                    }
                    break;
                }
                '*' => {
                    *in_block_comment = true;
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out
}

fn find_marker(comment: &str) -> Option<&'static str> {
    let todo = comment.find("TODO");
    let fixme = comment.find("FIXME");
    match (todo, fixme) {
        (Some(t), Some(f)) => Some(if t <= f { "TODO" } else { "FIXME" }),
        (Some(_), None) => Some("TODO"),
        (None, Some(_)) => Some("FIXME"),
        (None, None) => None,
    }
}

/// Whether `needle` occurs in `haystack` as a whole identifier.
fn contains_word(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let end = abs + needle.len();
        let before_ok = haystack[..abs]
            .chars()
            .next_back()
            .is_none_or(|c| !is_ident_char(c));
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !is_ident_char(c));
        if before_ok && after_ok {
            return true;
        }
        start = end;
    }
    false
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::lint_source;

    #[test]
    fn flags_unused_import() {
        let source = "import tt::util::ArrayList;\n";
        let diagnostics = lint_source(source);
        assert_eq!(
            diagnostics,
            vec!["warning[L0001]: unused import 'ArrayList'".to_string()]
        );
    }

    #[test]
    fn accepts_used_import() {
        let source = "import tt::util::ArrayList;\n// ArrayList is used below\n";
        assert!(lint_source(source).is_empty());
    }

    #[test]
    fn flags_todo_comment() {
        let source = "// TODO: handle the empty case\n";
        assert_eq!(
            lint_source(source),
            vec!["warning[L0002]: TODO marker at line 1".to_string()]
        );
    }

    #[test]
    fn flags_fixme_in_block_comment() {
        let source = "/*\n * FIXME: leak here\n */\n";
        let diagnostics = lint_source(source);
        assert_eq!(
            diagnostics,
            vec!["warning[L0002]: FIXME marker at line 2".to_string()]
        );
    }

    #[test]
    fn ignores_marker_in_string() {
        // Not a comment, so no marker should be reported.
        let source = "public fn main(): void {\n    io::println(\"TODO\");\n}\n";
        assert!(lint_source(source).is_empty());
    }

    #[test]
    fn clean_source_has_no_warnings() {
        let source = "public fn main(): void {\n    io::println(\"hi\");\n}\n";
        assert!(lint_source(source).is_empty());
    }

    #[test]
    fn unparsable_source_has_no_warnings() {
        assert!(lint_source("this is not valid titrate @@@").is_empty());
    }
}
