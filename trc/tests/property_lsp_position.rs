//! Property test: LSP UTF-16 position mapping round-trips.
//!
//! `offset_to_position` and `position_to_offset` are private to
//! `trc::dx::lsp`, so the property is checked through the public surface that
//! uses them. `references` converts an incoming LSP position to a character
//! index (`utf16_to_char`) and reports ranges back as UTF-16 positions
//! (`char_to_utf16`). For every identifier in a random document, querying every
//! valid UTF-16 offset of that identifier must return exactly its range -- the
//! two conversions are inverses over the identifier's whole extent.
//!
//! `document_symbols` ranges are checked against a reference line table: every
//! emitted position must name an existing line and a UTF-16 column inside it.
//!
//! Documents mix plain code with non-BMP characters (in strings and comments)
//! so multi-byte and surrogate-pair offsets are exercised. Fixed-seed LCG.

use trc::dx::lsp::{self, Json};
use trc::lexer::{self, Token};

/// 64-bit linear congruential generator (Numerical Recipes constants).
struct Lcg {
    state: u64,
}

impl Lcg {
    fn new(seed: u64) -> Self {
        Lcg {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state >> 32
    }

    /// Inclusive range.
    fn range(&mut self, lo: usize, hi: usize) -> usize {
        if hi <= lo {
            return lo;
        }
        lo + (self.next_u64() as usize % (hi - lo + 1))
    }
}

/// Lines that lex on their own, with non-BMP characters inside strings and
/// comments so byte offsets, char offsets and UTF-16 offsets all diverge.
const LINES: &[&str] = &[
    "let x = 1;",
    "let y = x + 2;",
    "fn main(): void {",
    "    let s = \"héllo 𝄞 😀\";",
    "    // comment é 𝄞",
    "}",
    "class Foo {",
    "    public int count;",
    "    public fn sum(): int { return this.count + 1; }",
    "}",
    "if (x > 0) { x = x - 1; }",
    "",
    "let z = s;",
    "for (n in 0..x) { io::println(n); }",
];

const ITERATIONS: usize = 500;

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

fn line_text<'a>(text: &'a str, line: usize, starts: &[usize]) -> Option<&'a str> {
    let start = *starts.get(line)?;
    if start > text.len() {
        return None;
    }
    let rest = &text[start..];
    Some(rest.split('\n').next().unwrap_or(rest))
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// Reference `offset_to_position`: byte offset -> (0-based line, UTF-16 column).
fn byte_to_position(text: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let before = &text[..offset];
    let line = before.bytes().filter(|&b| b == b'\n').count();
    let start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
    (line, utf16_len(&text[start..offset]))
}

/// UTF-16 offsets at code-point boundaries of `name` (0, then after each char).
fn utf16_boundaries(name: &str) -> Vec<usize> {
    let mut out = vec![0usize];
    let mut units = 0usize;
    for ch in name.chars() {
        units += ch.len_utf16();
        out.push(units);
    }
    out
}

fn document(rng: &mut Lcg) -> String {
    let count = rng.range(1, 8);
    let mut text = String::new();
    for index in 0..count {
        text.push_str(LINES[rng.range(0, LINES.len() - 1)]);
        if index + 1 < count {
            text.push('\n');
        }
    }
    if rng.range(0, 1) == 1 {
        text.push('\n');
    }
    text
}

fn position_valid(text: &str, line: usize, character: usize) -> bool {
    let starts = line_starts(text);
    match line_text(text, line, &starts) {
        Some(line_str) => character <= utf16_len(line_str),
        None => false,
    }
}

fn collect_positions(json: &Json, out: &mut Vec<(usize, usize)>) {
    match json {
        Json::Object(entries) => {
            let field = |key: &str| {
                entries
                    .iter()
                    .find(|(name, _)| name == key)
                    .and_then(|(_, value)| value.as_i64())
            };
            if let (Some(line), Some(character)) = (field("line"), field("character")) {
                out.push((line.max(0) as usize, character.max(0) as usize));
            }
            for (_, value) in entries {
                collect_positions(value, out);
            }
        }
        Json::Array(items) => {
            for item in items {
                collect_positions(item, out);
            }
        }
        _ => {}
    }
}

/// Check one document; returns whether the lexer accepted it.
fn check_document(text: &str, failures: &mut Vec<String>) -> bool {
    let tokens = match lexer::tokenize(text) {
        Ok(tokens) => tokens,
        Err(_) => return false,
    };
    let starts = line_starts(text);

    for token in &tokens {
        let name = match &token.token {
            Token::Identifier(name) => name,
            _ => continue,
        };
        let line = token.line - 1;
        let char_column = token.column - 1;
        let line_str = match line_text(text, line, &starts) {
            Some(line_str) => line_str,
            None => {
                failures.push(format!(
                    "identifier {:?} reports line {} but the document has no such line",
                    name, line
                ));
                continue;
            }
        };
        if line_str.chars().count() < char_column {
            failures.push(format!(
                "identifier {:?} reports column {} past the end of line {} ({:?})",
                name, char_column, line, line_str
            ));
            continue;
        }

        // position_to_offset's input side: the byte offset the compiler knows.
        let byte = starts[line]
            + line_str
                .chars()
                .take(char_column)
                .map(char::len_utf8)
                .sum::<usize>();
        // offset_to_position's output side, independently modelled.
        let (ref_line, ref_utf16) = byte_to_position(text, byte);
        if ref_line != line {
            failures.push(format!(
                "byte offset {} of {:?} maps to line {} but the token says {}",
                byte, name, ref_line, line
            ));
            continue;
        }

        let name_utf16 = utf16_len(name);
        for unit in utf16_boundaries(name) {
            let character = ref_utf16 + unit;
            let ranges = lsp::references(text, line, character);
            let expected = (line, ref_utf16, line, ref_utf16 + name_utf16);
            if !ranges.iter().any(|range| {
                (
                    range.start_line,
                    range.start_char,
                    range.end_line,
                    range.end_char,
                ) == expected
            }) {
                failures.push(format!(
                    "references({}, {}) for {:?} did not return {:?}; got {:?}\n--- document ---\n{}",
                    line, character, name, expected, ranges, text
                ));
            }
        }
    }

    // Every position emitted by offset_to_position must be a real position.
    let mut positions = Vec::new();
    for symbol in lsp::document_symbols(text) {
        collect_positions(&symbol, &mut positions);
    }
    for (line, character) in positions {
        if !position_valid(text, line, character) {
            failures.push(format!(
                "document symbol position ({}, {}) is outside the document\n--- document ---\n{}",
                line, character, text
            ));
        }
    }

    true
}

#[test]
fn lsp_positions_round_trip() {
    let mut rng = Lcg::new(0x4C53_5050_4F53_4954);
    let mut failures: Vec<String> = Vec::new();
    let mut lexed = 0usize;

    for _ in 0..ITERATIONS {
        let text = document(&mut rng);
        if check_document(&text, &mut failures) {
            lexed += 1;
        }
    }

    assert!(
        lexed > 0,
        "generator never produced a document the lexer accepted"
    );
    assert!(
        failures.is_empty(),
        "LSP position property reported {} failure(s), first ones:\n{}",
        failures.len(),
        failures
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
