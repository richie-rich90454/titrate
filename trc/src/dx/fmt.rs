//! Conservative formatter for Titrate source.
//!
//! The formatter is deliberately line-based and purely textual: it never
//! reorders or rewrites tokens. It only normalises whitespace that cannot
//! change the meaning of a line.

/// Format Titrate source.
///
/// Transformations:
/// * trailing whitespace on every line is removed,
/// * leading tabs are expanded to four spaces,
/// * blank lines at the end of the file are removed,
/// * the result ends with exactly one newline (unless it is empty).
///
/// Token content is left untouched: only leading indentation and line ends are
/// rewritten.
pub fn format_source(source: &str) -> String {
    let mut lines: Vec<String> = source.lines().map(normalize_line).collect();
    while lines.last().map(|line| line.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    if lines.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(source.len());
    for line in lines {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Trim the end of `line` and expand tabs in its leading indentation.
fn normalize_line(line: &str) -> String {
    let line = line.trim_end();
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    for ch in line.chars() {
        match ch {
            '\t' => out.push_str("    "),
            ' ' => out.push(' '),
            _ => break,
        }
        rest = &rest[ch.len_utf8()..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::format_source;

    #[test]
    fn strips_trailing_whitespace() {
        assert_eq!(format_source("let x = 1;   \n"), "let x = 1;\n");
    }

    #[test]
    fn expands_leading_tabs() {
        assert_eq!(format_source("\t\tlet x = 1;"), "        let x = 1;\n");
    }

    #[test]
    fn leaves_interior_tabs_alone() {
        assert_eq!(format_source("let\tx = 1;"), "let\tx = 1;\n");
    }

    #[test]
    fn ensures_single_final_newline() {
        assert_eq!(format_source("let x = 1;"), "let x = 1;\n");
        assert_eq!(format_source("let x = 1;\n\n\n"), "let x = 1;\n");
    }

    #[test]
    fn keeps_interior_blank_lines() {
        assert_eq!(format_source("a\n\nb\n"), "a\n\nb\n");
    }

    #[test]
    fn empty_input_stays_empty() {
        assert_eq!(format_source(""), "");
        assert_eq!(format_source("\n\n"), "");
    }

    #[test]
    fn is_idempotent() {
        let source = "\tfn main(): void {  \n\t\tio::println(\"hi\");\n\n\n";
        let once = format_source(source);
        assert_eq!(format_source(&once), once);
    }
}
