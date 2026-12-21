//! Minimal Language Server Protocol implementation (`trc lsp`).
//!
//! Speaks LSP over stdio using JSON-RPC with `Content-Length` framing. The
//! protocol surface is intentionally small:
//!
//! * lifecycle: `initialize`, `initialized`, `shutdown`, `exit`
//! * documents: `textDocument/didOpen`, `didChange`, `didClose`
//! * features: `textDocument/publishDiagnostics`, `textDocument/formatting`,
//!   `textDocument/hover`, `textDocument/completion`,
//!   `textDocument/definition`, `textDocument/documentSymbol`,
//!   `textDocument/references`, `textDocument/prepareRename`,
//!   `textDocument/rename`, `textDocument/codeAction`,
//!   `textDocument/inlayHint`
//!
//! Diagnostics come from the real compiler pipeline (lexer → parser →
//! analyzer), formatting reuses [`crate::dx::fmt`], and hover shows the
//! signature of the declaration under the cursor (falling back to the
//! enclosing function). Completion, definition and document symbols are
//! derived from the parsed AST plus the token stream for exact UTF-16
//! ranges; member completion after `.`/`::` reads the matching stdlib file
//! from the workspace `lib/tt` directory when one can be found.
//!
//! No JSON crate is used: the parser and writer below are a small,
//! dependency-free subset of JSON sufficient for LSP messages.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use crate::ast::{self, Declaration};
use crate::diagnostics::Diagnostic;
use crate::dx::fmt;
use crate::lexer::{self, SpannedToken, Token};
use crate::parser;

// ---------------------------------------------------------------------------
// Minimal JSON
// ---------------------------------------------------------------------------

/// A JSON value. Numbers keep their raw text so request ids round-trip exactly.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Parse a complete JSON document.
    pub fn parse(input: &str) -> Result<Json, String> {
        let mut p = JsonParser {
            bytes: input.as_bytes(),
            pos: 0,
        };
        p.skip_ws();
        let value = p.parse_value()?;
        p.skip_ws();
        if p.pos != p.bytes.len() {
            return Err("trailing characters after JSON value".to_string());
        }
        Ok(value)
    }

    /// Look up a key on an object value.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Number(raw) => raw.parse().ok(),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Serialize to compact JSON.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Number(raw) => out.push_str(raw),
            Json::String(s) => write_json_string(out, s),
            Json::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Json::Object(entries) => {
                out.push('{');
                for (i, (key, value)) in entries.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_json_string(out, key);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }
}

fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.pos += 1;
        }
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => Ok(Json::String(self.parse_string()?)),
            Some(b't') => {
                self.expect_literal("true")?;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.expect_literal("false")?;
                Ok(Json::Bool(false))
            }
            Some(b'n') => {
                self.expect_literal("null")?;
                Ok(Json::Null)
            }
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            _ => Err("unexpected character in JSON".to_string()),
        }
    }

    fn expect_literal(&mut self, literal: &str) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(literal.as_bytes()) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(format!("expected '{}'", literal))
        }
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')) {
            self.pos += 1;
        }
        let raw = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid number".to_string())?;
        raw.parse::<f64>().map_err(|_| format!("invalid number '{}'", raw))?;
        Ok(Json::Number(raw.to_string()))
    }

    fn parse_array(&mut self) -> Result<Json, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err("expected ',' or ']'".to_string()),
            }
        }
        Ok(Json::Array(items))
    }

    fn parse_object(&mut self) -> Result<Json, String> {
        self.pos += 1; // '{'
        let mut entries = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Object(entries));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err("expected ':'".to_string());
            }
            self.pos += 1;
            self.skip_ws();
            let value = self.parse_value()?;
            entries.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err("expected ',' or '}'".to_string()),
            }
        }
        Ok(Json::Object(entries))
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err("expected string".to_string());
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let b = self.peek().ok_or("unexpected end of string")?;
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = self.peek().ok_or("unexpected end of escape")?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.parse_hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&hi) {
                                if self.peek() == Some(b'\\') {
                                    self.pos += 1;
                                    if self.peek() == Some(b'u') {
                                        self.pos += 1;
                                        let lo = self.parse_hex4()?;
                                        0x10000
                                            + (((hi as u32) - 0xD800) << 10)
                                            + ((lo as u32).wrapping_sub(0xDC00))
                                    } else {
                                        hi as u32
                                    }
                                } else {
                                    hi as u32
                                }
                            } else {
                                hi as u32
                            };
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'));
                        }
                        _ => return Err("invalid escape".to_string()),
                    }
                }
                _ => {
                    let rest = std::str::from_utf8(&self.bytes[self.pos..])
                        .map_err(|_| "invalid utf-8".to_string())?;
                    let ch = rest.chars().next().ok_or("unexpected end")?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let b = self.peek().ok_or("unexpected end in \\u escape")?;
            let digit = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                b'A'..=b'F' => b - b'A' + 10,
                _ => return Err("invalid hex digit".to_string()),
            };
            value = value * 16 + digit as u16;
            self.pos += 1;
        }
        Ok(value)
    }
}

// Small constructors used when building responses.
fn jstr(value: &str) -> Json {
    Json::String(value.to_string())
}
fn jnum(value: impl ToString) -> Json {
    Json::Number(value.to_string())
}
fn jobj(entries: Vec<(&str, Json)>) -> Json {
    Json::Object(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

// ---------------------------------------------------------------------------
// Framing
// ---------------------------------------------------------------------------

/// Upper bound on a single framed message body. The client controls
/// `Content-Length`, so an unbounded value would let one header allocate
/// gigabytes before any body arrives.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// Read one framed message body. Returns `Ok(None)` at end of input.
pub fn read_message<R: BufRead>(reader: &mut R) -> io::Result<Option<String>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            content_length = rest.trim().parse().ok();
        }
        // Other headers (e.g. Content-Type) are ignored.
    }
    let length = match content_length {
        Some(length) => length,
        None => return Ok(None),
    };
    if length > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Content-Length {} exceeds the {} byte limit",
                length, MAX_MESSAGE_BYTES
            ),
        ));
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    Ok(Some(String::from_utf8_lossy(&body).into_owned()))
}

/// Write one framed message body.
pub fn write_message<W: Write>(writer: &mut W, body: &str) -> io::Result<()> {
    write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    writer.flush()
}

// ---------------------------------------------------------------------------
// Position mapping (LSP UTF-16 positions <-> byte offsets)
// ---------------------------------------------------------------------------

/// Byte offset of the start of a 0-based line, if the line exists.
fn line_start(text: &str, line: usize) -> Option<usize> {
    if line == 0 {
        return Some(0);
    }
    let mut count = 0;
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            count += 1;
            if count == line {
                return Some(i + 1);
            }
        }
    }
    None
}

/// Text of a 0-based line without its trailing newline.
fn line_text(text: &str, line: usize) -> Option<&str> {
    let start = line_start(text, line)?;
    let rest = &text[start..];
    Some(rest.split('\n').next().unwrap_or(rest))
}

/// Convert a character index on `line` to a UTF-16 code-unit index.
fn char_to_utf16(line: &str, char_index: usize) -> usize {
    line.chars().take(char_index).map(|c| c.len_utf16()).sum()
}

/// Convert a UTF-16 code-unit index on `line` to a character index.
fn utf16_to_char(line: &str, utf16_index: usize) -> usize {
    let mut units = 0;
    for (i, ch) in line.chars().enumerate() {
        if units >= utf16_index {
            return i;
        }
        units += ch.len_utf16();
    }
    line.chars().count()
}

/// Map an LSP position (0-based line, UTF-16 character) to a byte offset.
fn position_to_offset(text: &str, line: usize, character: usize) -> Option<usize> {
    let start = line_start(text, line)?;
    let line_str = line_text(text, line)?;
    let char_index = utf16_to_char(line_str, character);
    let byte_in_line: usize = line_str.chars().take(char_index).map(|c| c.len_utf8()).sum();
    Some(start + byte_in_line)
}

/// Map a byte offset to an LSP position (0-based line, UTF-16 character).
fn offset_to_position(text: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let before = &text[..offset];
    let line = before.bytes().filter(|&b| b == b'\n').count();
    let start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let character: usize = text[start..offset].chars().map(|c| c.len_utf16()).sum();
    (line, character)
}

/// Map the compiler's 1-based, character-based position to an LSP position.
fn compiler_pos_to_lsp(text: &str, line: usize, column: usize) -> (usize, usize) {
    let line0 = line.saturating_sub(1);
    let char_col0 = column.saturating_sub(1);
    let utf16 = line_text(text, line0)
        .map(|l| char_to_utf16(l, char_col0))
        .unwrap_or(char_col0);
    (line0, utf16)
}

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

/// One diagnostic ready to be published to the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspDiagnostic {
    pub line: usize,
    pub character: usize,
    pub end_line: usize,
    pub end_character: usize,
    pub severity: u8,
    pub code: String,
    pub message: String,
}

impl LspDiagnostic {
    // Call sites map over references, so keep the borrowed receiver.
    #[allow(clippy::wrong_self_convention)]
    fn to_json(&self) -> Json {
        jobj(vec![
            (
                "range",
                jobj(vec![
                    (
                        "start",
                        jobj(vec![
                            ("line", jnum(self.line)),
                            ("character", jnum(self.character)),
                        ]),
                    ),
                    (
                        "end",
                        jobj(vec![
                            ("line", jnum(self.end_line)),
                            ("character", jnum(self.end_character)),
                        ]),
                    ),
                ]),
            ),
            ("severity", jnum(self.severity)),
            ("code", jstr(&self.code)),
            ("source", jstr("titrate")),
            ("message", jstr(&self.message)),
        ])
    }
}

/// Run `text` through the lexer, parser and analyzer, collecting every error
/// as an LSP diagnostic with 0-based positions.
pub fn collect_diagnostics(text: &str) -> Vec<LspDiagnostic> {
    let mut out = Vec::new();
    let tokens = match lexer::tokenize(text) {
        Ok(tokens) => tokens,
        Err(err) => {
            let code = crate::errors::classify_lexer_error(&err);
            push_diagnostic(&mut out, text, &Diagnostic::from_display(&err, None), code);
            return out;
        }
    };
    let program = match parser::parse(tokens) {
        Ok(program) => program,
        Err(err) => {
            let code = crate::errors::classify_parse_error(&err);
            push_diagnostic(&mut out, text, &Diagnostic::from_display(&err, None), code);
            return out;
        }
    };
    if let Err(errors) = crate::analyzer::analyze(&program) {
        for err in &errors {
            let diagnostic = Diagnostic::from_display(err, None);
            let code = diagnostic.code.clone();
            push_diagnostic(&mut out, text, &diagnostic, &code);
        }
    }
    out
}

fn push_diagnostic(
    out: &mut Vec<LspDiagnostic>,
    text: &str,
    diagnostic: &Diagnostic,
    code: &str,
) {
    let (line, character) = match (diagnostic.line, diagnostic.column) {
        (Some(line), Some(column)) => compiler_pos_to_lsp(text, line, column),
        _ => (0, 0),
    };
    out.push(LspDiagnostic {
        line,
        character,
        end_line: line,
        end_character: character + 1,
        severity: 1, // Error
        code: code.to_string(),
        message: diagnostic.message.clone(),
    });
}

// ---------------------------------------------------------------------------
// Formatting
// ---------------------------------------------------------------------------

fn formatting_edits(text: &str) -> Vec<Json> {
    let formatted = fmt::format_source(text);
    if formatted == text {
        return Vec::new();
    }
    let (end_line, end_character) = offset_to_position(text, text.len());
    vec![jobj(vec![
        (
            "range",
            jobj(vec![
                (
                    "start",
                    jobj(vec![("line", jnum(0)), ("character", jnum(0))]),
                ),
                (
                    "end",
                    jobj(vec![
                        ("line", jnum(end_line)),
                        ("character", jnum(end_character)),
                    ]),
                ),
            ]),
        ),
        ("newText", jstr(&formatted)),
    ])]
}

// ---------------------------------------------------------------------------
// Hover
// ---------------------------------------------------------------------------

fn type_params_str(params: &[ast::TypeParam]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let names: Vec<String> = params.iter().map(|p| p.name.clone()).collect();
    format!("<{}>", names.join(", "))
}

fn params_str(params: &[ast::Param]) -> String {
    params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.typ))
        .collect::<Vec<_>>()
        .join(", ")
}

fn return_str(ret: &Option<ast::Type>) -> String {
    ret.as_ref()
        .map(|t| t.to_string())
        .unwrap_or_else(|| "void".to_string())
}

fn fn_signature(f: &ast::FnDecl) -> String {
    format!(
        "fn {}{}({}): {}",
        f.name,
        type_params_str(&f.type_params),
        params_str(&f.params),
        return_str(&f.return_type)
    )
}

fn method_signature(m: &ast::MethodDecl) -> String {
    format!(
        "fn {}{}({}): {}",
        m.name,
        type_params_str(&m.type_params),
        params_str(&m.params),
        return_str(&m.return_type)
    )
}

/// Signature for a declaration named `name`, searched recursively through
/// classes and enums.
fn signature_for_name(program: &ast::Program, name: &str) -> Option<String> {
    for decl in &program.declarations {
        match decl {
            Declaration::Function(f) if f.name == name => return Some(fn_signature(f)),
            Declaration::Class(c) => {
                if c.name == name {
                    return Some(format!("class {}", c.name));
                }
                for member in &c.members {
                    match member {
                        ast::ClassMember::Method(m) if m.name == name => {
                            return Some(method_signature(m))
                        }
                        ast::ClassMember::Constructor(m) if m.name == name || m.name == "init" => {
                            return Some(method_signature(m))
                        }
                        ast::ClassMember::Field(f) if f.name == name => {
                            return Some(format!("{}: {}", f.name, f.typ));
                        }
                        _ => {}
                    }
                }
            }
            Declaration::Interface(i) if i.name == name => {
                return Some(format!("interface {}", i.name))
            }
            Declaration::Enum(e) => {
                if e.name == name {
                    return Some(format!("enum {}", e.name));
                }
                for variant in &e.variants {
                    if variant.name == name {
                        return Some(format!("{}::{}", e.name, variant.name));
                    }
                }
            }
            Declaration::VarDecl(v) | Declaration::ConstDecl(v) if v.name == name => {
                return Some(match &v.typ {
                    Some(t) => format!("{}: {}", v.name, t),
                    None => v.name.clone(),
                });
            }
            _ => {}
        }
    }
    None
}

/// Signature of the function/method whose declaration is closest above `line`
/// (1-based), used as the hover fallback.
fn enclosing_signature(program: &ast::Program, line: u32) -> Option<String> {
    let mut best: Option<(u32, String)> = None;
    let mut consider = |span_line: u32, sig: String| {
        if span_line != 0 && span_line <= line {
            let replace = match best.as_ref() {
                Some((best_line, _)) => span_line >= *best_line,
                None => true,
            };
            if replace {
                best = Some((span_line, sig));
            }
        }
    };
    for decl in &program.declarations {
        match decl {
            Declaration::Function(f) => consider(f.span.line, fn_signature(f)),
            Declaration::Class(c) => {
                for member in &c.members {
                    match member {
                        ast::ClassMember::Method(m) => consider(m.span.line, method_signature(m)),
                        ast::ClassMember::Constructor(m) => {
                            consider(m.span.line, method_signature(m))
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    best.map(|(_, sig)| sig)
}

/// Compute hover text at an LSP position, if any.
pub fn hover(text: &str, line: usize, character: usize) -> Option<String> {
    let tokens = lexer::tokenize(text).ok()?;
    let program = parser::parse(tokens.clone()).ok()?;
    let line_str = line_text(text, line)?;
    let char_col = utf16_to_char(line_str, character);

    let word = tokens.iter().find_map(|token| {
        if token.line != line + 1 {
            return None;
        }
        let start = token.column.saturating_sub(1);
        let rendered = token.token.to_string();
        let len = rendered.chars().count();
        if char_col >= start && char_col <= start + len {
            if let Token::Identifier(name) = &token.token {
                return Some(name.clone());
            }
        }
        None
    });

    if let Some(name) = word {
        if let Some(signature) = signature_for_name(&program, &name) {
            return Some(signature);
        }
    }

    enclosing_signature(&program, line as u32 + 1)
}

// ---------------------------------------------------------------------------
// Completion, definition, document symbols, references
// ---------------------------------------------------------------------------

/// A half-open LSP range (0-based line, UTF-16 columns).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start_line: usize,
    pub start_char: usize,
    pub end_line: usize,
    pub end_char: usize,
}

impl Range {
    // Call sites map over references, so keep the borrowed receiver.
    #[allow(clippy::wrong_self_convention)]
    fn to_json(&self) -> Json {
        jobj(vec![
            (
                "start",
                jobj(vec![
                    ("line", jnum(self.start_line)),
                    ("character", jnum(self.start_char)),
                ]),
            ),
            (
                "end",
                jobj(vec![
                    ("line", jnum(self.end_line)),
                    ("character", jnum(self.end_char)),
                ]),
            ),
        ])
    }
}

fn parse_program(text: &str) -> Option<(Vec<SpannedToken>, ast::Program)> {
    let tokens = lexer::tokenize(text).ok()?;
    let program = parser::parse(tokens.clone()).ok()?;
    Some((tokens, program))
}

/// Rendered length in chars of a token, matching its `Display` output.
fn token_char_len(token: &Token) -> usize {
    token.to_string().chars().count()
}

/// Identifier token covering `character` (UTF-16) on `line` (0-based).
fn identifier_at<'a>(
    text: &str,
    tokens: &'a [SpannedToken],
    line: usize,
    character: usize,
) -> Option<&'a SpannedToken> {
    let line_str = line_text(text, line)?;
    let char_index = utf16_to_char(line_str, character);
    tokens.iter().find(|token| {
        token.line == line + 1
            && matches!(&token.token, Token::Identifier(_))
            && {
                let start = token.column.saturating_sub(1);
                char_index >= start && char_index <= start + token_char_len(&token.token)
            }
    })
}

fn identifier_range(text: &str, token: &SpannedToken) -> Option<Range> {
    let name = match &token.token {
        Token::Identifier(name) => name,
        _ => return None,
    };
    let line = token.line.checked_sub(1)?;
    let line_str = line_text(text, line)?;
    let start = char_to_utf16(line_str, token.column.saturating_sub(1));
    let len: usize = name.chars().map(char::len_utf16).sum();
    Some(Range {
        start_line: line,
        start_char: start,
        end_line: line,
        end_char: start + len,
    })
}

/// First identifier token named `name` at or after `after` (1-based).
fn find_name_token<'a>(
    tokens: &'a [SpannedToken],
    name: &str,
    after: ast::Span,
) -> Option<&'a SpannedToken> {
    tokens.iter().find(|token| {
        matches!(&token.token, Token::Identifier(n) if n == name)
            && (token.line > after.line as usize
                || (token.line == after.line as usize && token.column >= after.column as usize))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SymKind {
    Function,
    Method,
    Constructor,
    Class,
    Interface,
    Enum,
    Field,
    Variable,
    Constant,
}

#[derive(Debug, Clone)]
struct Symbol {
    name: String,
    kind: SymKind,
    span: ast::Span,
    detail: String,
}

fn collect_symbols(program: &ast::Program) -> Vec<Symbol> {
    let mut out = Vec::new();
    for decl in &program.declarations {
        match decl {
            Declaration::Function(f) => out.push(Symbol {
                name: f.name.clone(),
                kind: SymKind::Function,
                span: f.span,
                detail: fn_signature(f),
            }),
            Declaration::Class(c) => {
                out.push(Symbol {
                    name: c.name.clone(),
                    kind: SymKind::Class,
                    span: c.span,
                    detail: format!("class {}", c.name),
                });
                for member in &c.members {
                    match member {
                        ast::ClassMember::Field(f) => out.push(Symbol {
                            name: f.name.clone(),
                            kind: SymKind::Field,
                            span: f.span,
                            detail: format!("{}: {}", f.name, f.typ),
                        }),
                        ast::ClassMember::Method(m) => out.push(Symbol {
                            name: m.name.clone(),
                            kind: SymKind::Method,
                            span: m.span,
                            detail: method_signature(m),
                        }),
                        ast::ClassMember::Constructor(m) => out.push(Symbol {
                            name: m.name.clone(),
                            kind: SymKind::Constructor,
                            span: m.span,
                            detail: method_signature(m),
                        }),
                    }
                }
            }
            Declaration::Interface(i) => out.push(Symbol {
                name: i.name.clone(),
                kind: SymKind::Interface,
                span: i.span,
                detail: format!("interface {}", i.name),
            }),
            Declaration::Enum(e) => out.push(Symbol {
                name: e.name.clone(),
                kind: SymKind::Enum,
                span: e.span,
                detail: format!("enum {}", e.name),
            }),
            Declaration::VarDecl(v) => out.push(Symbol {
                name: v.name.clone(),
                kind: SymKind::Variable,
                span: v.span,
                detail: match &v.typ {
                    Some(t) => format!("{}: {}", v.name, t),
                    None => v.name.clone(),
                },
            }),
            Declaration::ConstDecl(v) => out.push(Symbol {
                name: v.name.clone(),
                kind: SymKind::Constant,
                span: v.span,
                detail: match &v.typ {
                    Some(t) => format!("{}: {}", v.name, t),
                    None => v.name.clone(),
                },
            }),
        }
    }
    out
}

#[derive(Debug, Clone, Default)]
struct ScopeInfo {
    start_line: u32,
    /// Parameter name plus the span of its owning function.
    params: Vec<(String, ast::Span)>,
    locals: Vec<(String, ast::Span)>,
    fields: Vec<(String, ast::Span)>,
}

fn collect_locals_stmt(stmt: &ast::Stmt, out: &mut Vec<(String, ast::Span)>) {
    match stmt {
        ast::Stmt::Block(block) => collect_locals_block(block, out),
        ast::Stmt::VarDecl(v) | ast::Stmt::ConstDecl(v) => out.push((v.name.clone(), v.span)),
        ast::Stmt::TupleDestructure { names, span, .. } => {
            for name in names {
                out.push((name.clone(), *span));
            }
        }
        ast::Stmt::If(i) => {
            collect_locals_block(&i.then_branch, out);
            if let Some(else_branch) = &i.else_branch {
                collect_locals_block(else_branch, out);
            }
        }
        ast::Stmt::While(w) => collect_locals_block(&w.body, out),
        ast::Stmt::DoWhile(w) => collect_locals_block(&w.body, out),
        ast::Stmt::WhileLet(w) => {
            out.push((w.var_name.clone(), w.span));
            collect_locals_block(&w.body, out);
        }
        ast::Stmt::For(f) => {
            out.push((f.var.clone(), f.span));
            collect_locals_block(&f.body, out);
        }
        ast::Stmt::CFor(c) => {
            if let Some(init) = &c.init {
                collect_locals_stmt(init, out);
            }
            collect_locals_block(&c.body, out);
        }
        ast::Stmt::Switch(s) => {
            for case in &s.cases {
                collect_locals_block(&case.body, out);
            }
            if let Some(default) = &s.default {
                collect_locals_block(default, out);
            }
        }
        ast::Stmt::With(w) => {
            if let Some(name) = &w.var_name {
                out.push((name.clone(), w.span));
            }
            collect_locals_block(&w.body, out);
        }
        ast::Stmt::TryCatch {
            try_block,
            catch_var,
            catch_block,
            span,
            ..
        } => {
            collect_locals_block(try_block, out);
            out.push((catch_var.clone(), *span));
            collect_locals_block(catch_block, out);
        }
        _ => {}
    }
}

fn collect_locals_block(block: &ast::Block, out: &mut Vec<(String, ast::Span)>) {
    for stmt in block {
        collect_locals_stmt(stmt, out);
    }
}

fn collect_scopes(program: &ast::Program) -> Vec<ScopeInfo> {
    let mut scopes = Vec::new();
    for decl in &program.declarations {
        match decl {
            Declaration::Function(f) => {
                let mut locals = Vec::new();
                collect_locals_block(&f.body, &mut locals);
                scopes.push(ScopeInfo {
                    start_line: f.span.line,
                    params: f.params.iter().map(|p| (p.name.clone(), f.span)).collect(),
                    locals,
                    fields: Vec::new(),
                });
            }
            Declaration::Class(c) => {
                let fields: Vec<(String, ast::Span)> = c
                    .members
                    .iter()
                    .filter_map(|member| match member {
                        ast::ClassMember::Field(f) => Some((f.name.clone(), f.span)),
                        _ => None,
                    })
                    .collect();
                for member in &c.members {
                    if let ast::ClassMember::Method(m) | ast::ClassMember::Constructor(m) = member {
                        let mut locals = Vec::new();
                        collect_locals_block(&m.body, &mut locals);
                        scopes.push(ScopeInfo {
                            start_line: m.span.line,
                            params: m.params.iter().map(|p| (p.name.clone(), m.span)).collect(),
                            locals,
                            fields: fields.clone(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    scopes
}

/// Innermost scope whose declaration starts at or before `line` (0-based).
fn enclosing_scope(scopes: &[ScopeInfo], line: usize) -> Option<&ScopeInfo> {
    let cursor_line = line as u32 + 1;
    scopes
        .iter()
        .filter(|scope| scope.start_line != 0 && scope.start_line <= cursor_line)
        .max_by_key(|scope| scope.start_line)
}

fn completion_kind(kind: SymKind) -> u8 {
    match kind {
        SymKind::Method => 2,
        SymKind::Function => 3,
        SymKind::Constructor => 4,
        SymKind::Field => 5,
        SymKind::Variable => 6,
        SymKind::Class => 7,
        SymKind::Interface => 8,
        SymKind::Enum => 13,
        SymKind::Constant => 21,
    }
}

fn completion_item(label: &str, kind: u8, detail: Option<&str>) -> Json {
    let mut entries = vec![("label", jstr(label)), ("kind", jnum(kind))];
    if let Some(detail) = detail {
        entries.push(("detail", jstr(detail)));
    }
    jobj(entries)
}

fn completions_from_program(program: &ast::Program, line: usize) -> Vec<Json> {
    let mut items = Vec::new();
    let scopes = collect_scopes(program);
    if let Some(scope) = enclosing_scope(&scopes, line) {
        let cursor_line = line as u32 + 1;
        for (name, _) in &scope.params {
            items.push(completion_item(name, 6, Some("parameter")));
        }
        for (name, span) in &scope.locals {
            if span.line <= cursor_line {
                items.push(completion_item(name, 6, Some("local")));
            }
        }
        for (name, _) in &scope.fields {
            items.push(completion_item(name, 5, Some("field")));
        }
    }
    for symbol in collect_symbols(program) {
        items.push(completion_item(
            &symbol.name,
            completion_kind(symbol.kind),
            Some(&symbol.detail),
        ));
    }
    for import in &program.imports {
        if let Some(last) = import.path.last() {
            if last != "*" {
                items.push(completion_item(last, 9, Some("module")));
            }
        }
    }
    items
}

/// Receiver identifier before a `.` or `::` at the cursor, if any.
fn member_receiver_at(
    text: &str,
    tokens: &[SpannedToken],
    line: usize,
    character: usize,
) -> Option<String> {
    let line_str = line_text(text, line)?;
    let char_index = utf16_to_char(line_str, character);
    let on_line: Vec<&SpannedToken> = tokens.iter().filter(|t| t.line == line + 1).collect();
    let mut last_before = None;
    for (i, token) in on_line.iter().enumerate() {
        if token.column.saturating_sub(1) < char_index {
            last_before = Some(i);
        } else {
            break;
        }
    }
    let index = last_before?;
    if !matches!(&on_line[index].token, Token::Dot | Token::ColonColon) {
        return None;
    }
    on_line[..index].iter().rev().find_map(|token| match &token.token {
        Token::Identifier(name) => Some(name.clone()),
        _ => None,
    })
}

/// Members of a stdlib module source: public top-level functions, class
/// members, interface methods and enum variants.
fn member_completions_from_source(source: &str) -> Vec<Json> {
    let tokens = match lexer::tokenize(source) {
        Ok(tokens) => tokens,
        Err(_) => return Vec::new(),
    };
    let program = match parser::parse(tokens) {
        Ok(program) => program,
        Err(_) => return Vec::new(),
    };
    let mut items = Vec::new();
    for decl in &program.declarations {
        match decl {
            Declaration::Function(f) if f.access == ast::Access::Public => {
                items.push(completion_item(&f.name, 3, Some(&fn_signature(f))));
            }
            Declaration::Class(c) => {
                for member in &c.members {
                    match member {
                        ast::ClassMember::Field(f) if f.access == ast::Access::Public => {
                            items.push(completion_item(
                                &f.name,
                                5,
                                Some(&format!("{}: {}", f.name, f.typ)),
                            ));
                        }
                        ast::ClassMember::Method(m) if m.access == ast::Access::Public => {
                            items.push(completion_item(&m.name, 2, Some(&method_signature(m))));
                        }
                        ast::ClassMember::Constructor(m) if m.access == ast::Access::Public => {
                            items.push(completion_item(&m.name, 4, Some(&method_signature(m))));
                        }
                        _ => {}
                    }
                }
            }
            Declaration::Interface(i) => {
                for method in &i.methods {
                    items.push(completion_item(
                        &method.name,
                        2,
                        Some(&format!("fn {}({})", method.name, params_str(&method.params))),
                    ));
                }
            }
            Declaration::Enum(e) => {
                for variant in &e.variants {
                    items.push(completion_item(&variant.name, 20, Some(&e.name)));
                }
            }
            Declaration::VarDecl(v) | Declaration::ConstDecl(v) => {
                items.push(completion_item(&v.name, 6, None));
            }
            _ => {}
        }
    }
    items
}

fn definition_at(
    text: &str,
    tokens: &[SpannedToken],
    program: &ast::Program,
    line: usize,
    character: usize,
) -> Option<Range> {
    let word = identifier_at(text, tokens, line, character)?;
    let name = match &word.token {
        Token::Identifier(name) => name.clone(),
        _ => return None,
    };
    let cursor_line = line as u32 + 1;
    let scopes = collect_scopes(program);
    if let Some(scope) = enclosing_scope(&scopes, line) {
        for (local, span) in scope.locals.iter().rev() {
            if *local == name && span.line <= cursor_line {
                if let Some(token) = find_name_token(tokens, &name, *span) {
                    return identifier_range(text, token);
                }
            }
        }
        for (param, owner) in &scope.params {
            if *param == name {
                if let Some(token) = find_name_token(tokens, &name, *owner) {
                    return identifier_range(text, token);
                }
            }
        }
        for (field, span) in &scope.fields {
            if *field == name {
                if let Some(token) = find_name_token(tokens, &name, *span) {
                    return identifier_range(text, token);
                }
            }
        }
    }
    for symbol in collect_symbols(program) {
        if symbol.name == name {
            if let Some(token) = find_name_token(tokens, &name, symbol.span) {
                return identifier_range(text, token);
            }
        }
    }
    None
}

fn symbol_json_at(
    text: &str,
    tokens: &[SpannedToken],
    name: &str,
    kind: u8,
    span: ast::Span,
    detail: Option<String>,
    children: Vec<Json>,
) -> Option<Json> {
    let token = find_name_token(tokens, name, span)?;
    let range = identifier_range(text, token)?;
    Some(document_symbol_json(name, kind, range, detail, children))
}

fn document_symbol_json(
    name: &str,
    kind: u8,
    range: Range,
    detail: Option<String>,
    children: Vec<Json>,
) -> Json {
    let mut entries = vec![
        ("name", jstr(name)),
        ("kind", jnum(kind)),
        ("range", range.to_json()),
        ("selectionRange", range.to_json()),
    ];
    if let Some(detail) = detail {
        entries.push(("detail", jstr(&detail)));
    }
    if !children.is_empty() {
        entries.push(("children", Json::Array(children)));
    }
    jobj(entries)
}

fn document_symbols_from_program(
    text: &str,
    tokens: &[SpannedToken],
    program: &ast::Program,
) -> Vec<Json> {
    let mut out = Vec::new();
    for decl in &program.declarations {
        match decl {
            Declaration::Function(f) => {
                if let Some(symbol) = symbol_json_at(
                    text, tokens, &f.name, 12, f.span,
                    Some(fn_signature(f)), Vec::new(),
                ) {
                    out.push(symbol);
                }
            }
            Declaration::Class(c) => {
                let mut children = Vec::new();
                for member in &c.members {
                    let symbol = match member {
                        ast::ClassMember::Field(f) => symbol_json_at(
                            text, tokens, &f.name, 8, f.span,
                            Some(format!("{}: {}", f.name, f.typ)), Vec::new(),
                        ),
                        ast::ClassMember::Method(m) => symbol_json_at(
                            text, tokens, &m.name, 6, m.span,
                            Some(method_signature(m)), Vec::new(),
                        ),
                        ast::ClassMember::Constructor(m) => symbol_json_at(
                            text, tokens, &m.name, 9, m.span,
                            Some(method_signature(m)), Vec::new(),
                        ),
                    };
                    children.extend(symbol);
                }
                if let Some(symbol) = symbol_json_at(
                    text, tokens, &c.name, 5, c.span,
                    Some(format!("class {}", c.name)), children,
                ) {
                    out.push(symbol);
                }
            }
            Declaration::Interface(i) => {
                let mut children = Vec::new();
                let mut after = i.span;
                for method in &i.methods {
                    if let Some(token) = find_name_token(tokens, &method.name, after) {
                        after = ast::Span::new(token.line as u32, token.column as u32);
                        if let Some(range) = identifier_range(text, token) {
                            children.push(document_symbol_json(
                                &method.name,
                                6,
                                range,
                                Some(format!("fn {}({})", method.name, params_str(&method.params))),
                                Vec::new(),
                            ));
                        }
                    }
                }
                if let Some(symbol) = symbol_json_at(
                    text, tokens, &i.name, 11, i.span,
                    Some(format!("interface {}", i.name)), children,
                ) {
                    out.push(symbol);
                }
            }
            Declaration::Enum(e) => {
                let mut children = Vec::new();
                let mut after = e.span;
                for variant in &e.variants {
                    if let Some(token) = find_name_token(tokens, &variant.name, after) {
                        after = ast::Span::new(token.line as u32, token.column as u32);
                        if let Some(range) = identifier_range(text, token) {
                            children.push(document_symbol_json(
                                &variant.name,
                                22,
                                range,
                                Some(e.name.clone()),
                                Vec::new(),
                            ));
                        }
                    }
                }
                if let Some(symbol) = symbol_json_at(
                    text, tokens, &e.name, 10, e.span,
                    Some(format!("enum {}", e.name)), children,
                ) {
                    out.push(symbol);
                }
            }
            Declaration::VarDecl(v) => {
                if let Some(symbol) = symbol_json_at(
                    text, tokens, &v.name, 13, v.span,
                    v.typ.as_ref().map(|t| t.to_string()), Vec::new(),
                ) {
                    out.push(symbol);
                }
            }
            Declaration::ConstDecl(v) => {
                if let Some(symbol) = symbol_json_at(
                    text, tokens, &v.name, 14, v.span,
                    v.typ.as_ref().map(|t| t.to_string()), Vec::new(),
                ) {
                    out.push(symbol);
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// stdlib module resolution for member completion
// ---------------------------------------------------------------------------

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Convert a `file://` URI into a local path.
fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let decoded = percent_decode(rest);
    if cfg!(windows) {
        let trimmed = decoded.strip_prefix('/').unwrap_or(&decoded);
        Some(PathBuf::from(trimmed.replace('/', "\\")))
    } else {
        Some(PathBuf::from(decoded))
    }
}

/// Convert a local path into a `file://` URI.
fn path_to_uri(path: &Path) -> String {
    let mut text = path.to_string_lossy().replace('\\', "/");
    if !text.starts_with('/') {
        text.insert(0, '/');
    }
    format!("file://{}", text)
}

/// Walk ancestors of `start` looking for a `lib/tt` directory.
fn find_stdlib_root(start: &Path) -> Option<PathBuf> {
    for ancestor in start.ancestors() {
        let candidate = ancestor.join("lib").join("tt");
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

fn find_module_by_stem(root: &Path, stem: &str) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("tr") {
                if let Some(name) = path.file_stem().and_then(|s| s.to_str()) {
                    if name.eq_ignore_ascii_case(stem) {
                        return Some(path);
                    }
                }
            }
        }
    }
    None
}

/// Import declarations recovered from the token stream. Kept separate from
/// the AST so member completion still works while the document is mid-edit
/// and does not parse.
fn imports_from_tokens(tokens: &[SpannedToken]) -> Vec<ast::Import> {
    let mut imports = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if !matches!(&tokens[i].token, Token::Import) {
            i += 1;
            continue;
        }
        let span = ast::Span::new(tokens[i].line as u32, tokens[i].column as u32);
        i += 1;
        let mut path = Vec::new();
        let mut glob = false;
        while i < tokens.len() {
            match &tokens[i].token {
                Token::Identifier(name) => path.push(name.clone()),
                Token::Star => glob = true,
                Token::Semicolon => break,
                _ => {}
            }
            i += 1;
        }
        imports.push(ast::Import { path, glob, span });
        i += 1;
    }
    imports
}

/// Resolve a receiver name to a stdlib module file: first through the
/// document's imports, then by a case-insensitive file-stem search.
fn resolve_module(root: &Path, receiver: &str, imports: &[ast::Import]) -> Option<PathBuf> {
    for import in imports {
        if import.glob {
            continue;
        }
        let last = import.path.last()?;
        if !last.eq_ignore_ascii_case(receiver) {
            continue;
        }
        let mut segments: Vec<&str> = import.path.iter().map(String::as_str).collect();
        if segments.first() == Some(&"tt") {
            segments.remove(0);
        }
        let file = format!("{}.tr", segments.pop()?);
        let mut path = root.to_path_buf();
        for segment in segments {
            path.push(segment);
        }
        path.push(file);
        if path.is_file() {
            return Some(path);
        }
    }
    find_module_by_stem(root, receiver)
}

/// Index of the modules under a workspace's `lib/tt` tree. Built once from the
/// workspace roots and rebuilt when watched files change.
#[derive(Debug, Clone, Default)]
pub struct ModuleIndex {
    /// Lowercased file stem -> path.
    by_stem: HashMap<String, PathBuf>,
    /// Dotted module path (`tt.demo.Widget` and `demo.Widget`) -> path.
    by_module: HashMap<String, PathBuf>,
}

impl ModuleIndex {
    /// Build an index from workspace roots, each searched for a `lib/tt` tree.
    pub fn from_workspace_roots(roots: &[PathBuf]) -> Self {
        let mut index = ModuleIndex::default();
        for root in roots {
            if let Some(stdlib) = find_stdlib_root(root) {
                index.add_tree(&stdlib);
            }
        }
        index
    }

    fn add_tree(&mut self, stdlib: &Path) {
        let mut stack = vec![stdlib.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("tr") {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    self.by_stem
                        .entry(stem.to_ascii_lowercase())
                        .or_insert_with(|| path.clone());
                }
                let rel = match path.strip_prefix(stdlib) {
                    Ok(rel) => rel,
                    Err(_) => continue,
                };
                let mut segments: Vec<String> = rel
                    .components()
                    .filter_map(|c| c.as_os_str().to_str().map(str::to_string))
                    .collect();
                if let Some(last) = segments.last_mut() {
                    if let Some(stem) = last.strip_suffix(".tr") {
                        *last = stem.to_string();
                    }
                }
                let dotted = segments.join(".");
                self.by_module
                    .insert(format!("tt.{}", dotted), path.clone());
                self.by_module.insert(dotted, path);
            }
        }
    }

    /// Resolve an import path (`tt::x::Y`) to a module file, falling back to a
    /// case-insensitive file-stem match.
    pub fn resolve(&self, path: &[String]) -> Option<PathBuf> {
        let dotted = path.join(".");
        self.by_module
            .get(&dotted)
            .or_else(|| self.by_module.get(&format!("tt.{}", dotted)))
            .or_else(|| {
                path.last()
                    .and_then(|stem| self.by_stem.get(&stem.to_ascii_lowercase()))
            })
            .cloned()
    }
}

/// Completion at a position, resolving `receiver.member` against the stdlib
/// when `base_dir` sits inside a workspace that has `lib/tt`.
pub fn completion(
    text: &str,
    line: usize,
    character: usize,
    base_dir: Option<&Path>,
) -> Vec<Json> {
    let tokens = match lexer::tokenize(text) {
        Ok(tokens) => tokens,
        Err(_) => return Vec::new(),
    };
    if let Some(receiver) = member_receiver_at(text, &tokens, line, character) {
        let root = match base_dir.and_then(find_stdlib_root) {
            Some(root) => root,
            None => return Vec::new(),
        };
        let imports = imports_from_tokens(&tokens);
        let path = match resolve_module(&root, &receiver, &imports) {
            Some(path) => path,
            None => return Vec::new(),
        };
        return std::fs::read_to_string(path)
            .map(|source| member_completions_from_source(&source))
            .unwrap_or_default();
    }
    match parser::parse(tokens) {
        Ok(program) => completions_from_program(&program, line),
        Err(_) => Vec::new(),
    }
}

/// Definition location for the identifier at a position.
pub fn definition(text: &str, line: usize, character: usize) -> Option<Range> {
    let (tokens, program) = parse_program(text)?;
    definition_at(text, &tokens, &program, line, character)
}

/// Outline of the declarations in a document.
pub fn document_symbols(text: &str) -> Vec<Json> {
    let (tokens, program) = match parse_program(text) {
        Some(parsed) => parsed,
        None => return Vec::new(),
    };
    document_symbols_from_program(text, &tokens, &program)
}

/// Every occurrence of the identifier at a position (declaration included).
/// Scope is not resolved, so shadowed names all match.
pub fn references(text: &str, line: usize, character: usize) -> Vec<Range> {
    let tokens = match lexer::tokenize(text) {
        Ok(tokens) => tokens,
        Err(_) => return Vec::new(),
    };
    let name = match identifier_at(text, &tokens, line, character) {
        Some(word) => match &word.token {
            Token::Identifier(name) => name.clone(),
            _ => return Vec::new(),
        },
        None => return Vec::new(),
    };
    ranges_for_name(text, &tokens, &name)
}

/// Identifier name at a position, if the position is on an identifier.
fn identifier_name_at(text: &str, line: usize, character: usize) -> Option<String> {
    let tokens = lexer::tokenize(text).ok()?;
    match &identifier_at(text, &tokens, line, character)?.token {
        Token::Identifier(name) => Some(name.clone()),
        _ => None,
    }
}

/// Ranges of every identifier token named `name` in `text`.
fn ranges_for_name(text: &str, tokens: &[SpannedToken], name: &str) -> Vec<Range> {
    tokens
        .iter()
        .filter(|token| matches!(&token.token, Token::Identifier(n) if n == name))
        .filter_map(|token| identifier_range(text, token))
        .collect()
}

// ---------------------------------------------------------------------------
// Rename, code actions, inlay hints
// ---------------------------------------------------------------------------

/// Whether `name` lexes to a single identifier token, so it is a legal
/// replacement name (rejects keywords and malformed input via the real lexer).
fn is_valid_identifier(name: &str) -> bool {
    let tokens = match lexer::tokenize(name) {
        Ok(tokens) => tokens,
        Err(_) => return false,
    };
    let mut significant = tokens
        .iter()
        .filter(|token| !matches!(token.token, Token::Eof));
    match (significant.next(), significant.next()) {
        (Some(token), None) => matches!(&token.token, Token::Identifier(n) if n == name),
        _ => false,
    }
}

/// Whether `name` at `line` denotes a renameable symbol: a parameter or local
/// in the enclosing scope, or a top-level declaration.
fn is_renameable(program: &ast::Program, scopes: &[ScopeInfo], name: &str, line: usize) -> bool {
    let cursor_line = line as u32 + 1;
    if let Some(scope) = enclosing_scope(scopes, line) {
        if scope.params.iter().any(|(param, _)| param == name) {
            return true;
        }
        if scope
            .locals
            .iter()
            .any(|(local, span)| local == name && span.line <= cursor_line)
        {
            return true;
        }
    }
    program.declarations.iter().any(|decl| match decl {
        Declaration::Function(f) => f.name == name,
        Declaration::Class(c) => c.name == name,
        Declaration::Interface(i) => i.name == name,
        Declaration::Enum(e) => e.name == name,
        Declaration::VarDecl(v) | Declaration::ConstDecl(v) => v.name == name,
    })
}

/// Range of the identifier that may be renamed at a position, if it names a
/// local, parameter or top-level declaration.
pub fn prepare_rename(text: &str, line: usize, character: usize) -> Option<Range> {
    let (tokens, program) = parse_program(text)?;
    let word = identifier_at(text, &tokens, line, character)?;
    let name = match &word.token {
        Token::Identifier(name) => name,
        _ => return None,
    };
    let scopes = collect_scopes(&program);
    if !is_renameable(&program, &scopes, name, line) {
        return None;
    }
    identifier_range(text, word)
}

/// Every occurrence to rewrite when renaming the identifier at a position.
/// Reuses [`references`], so shadowed names with the same spelling are renamed
/// together. Returns `None` when the position is not renameable or the new
/// name is not a valid identifier.
pub fn rename(text: &str, line: usize, character: usize, new_name: &str) -> Option<Vec<Range>> {
    if !is_valid_identifier(new_name) {
        return None;
    }
    prepare_rename(text, line, character)?;
    let ranges = references(text, line, character);
    if ranges.is_empty() {
        None
    } else {
        Some(ranges)
    }
}

fn ranges_overlap(a: &Range, b: &Range) -> bool {
    let a_start = (a.start_line, a.start_char);
    let a_end = (a.end_line, a.end_char);
    let b_start = (b.start_line, b.start_char);
    let b_end = (b.end_line, b.end_char);
    a_start <= b_end && b_start <= a_end
}

fn diagnostic_range(diagnostic: &LspDiagnostic) -> Range {
    Range {
        start_line: diagnostic.line,
        start_char: diagnostic.character,
        end_line: diagnostic.end_line,
        end_char: diagnostic.end_character,
    }
}

/// A quick fix that inserts the `;` the parser expected, when the diagnostic
/// says `Expected ;, ...`. The semicolon goes after the last non-whitespace
/// character before the position the parser stopped at.
fn semicolon_quickfix(text: &str, uri: &str, diagnostic: &LspDiagnostic) -> Option<Json> {
    if !diagnostic.message.starts_with("Expected ;") {
        return None;
    }
    let offset = position_to_offset(text, diagnostic.line, diagnostic.character)?;
    let trimmed = text[..offset].trim_end().len();
    let last = text[..trimmed].chars().next_back()?;
    // Only after something a statement could end with.
    if !(last.is_alphanumeric() || matches!(last, ')' | ']' | '"' | '\'' | '_')) {
        return None;
    }
    let (line, character) = offset_to_position(text, trimmed);
    let range = Range {
        start_line: line,
        start_char: character,
        end_line: line,
        end_char: character,
    };
    let edit = jobj(vec![("range", range.to_json()), ("newText", jstr(";"))]);
    Some(jobj(vec![
        ("title", jstr("Insert missing ';'")),
        ("kind", jstr("quickfix")),
        ("diagnostics", Json::Array(vec![diagnostic.to_json()])),
        (
            "edit",
            jobj(vec![(
                "changes",
                Json::Object(vec![(uri.to_string(), Json::Array(vec![edit]))]),
            )]),
        ),
    ]))
}

/// Quick fixes for the diagnostics that overlap `range`, computable from the
/// existing diagnostic text alone.
pub fn code_actions(text: &str, uri: &str, range: &Range) -> Vec<Json> {
    collect_diagnostics(text)
        .iter()
        .filter(|diagnostic| ranges_overlap(&diagnostic_range(diagnostic), range))
        .filter_map(|diagnostic| semicolon_quickfix(text, uri, diagnostic))
        .collect()
}

fn inlay_hint_json(line: usize, character: usize, label: &str) -> Json {
    jobj(vec![
        (
            "position",
            jobj(vec![("line", jnum(line)), ("character", jnum(character))]),
        ),
        ("label", jstr(label)),
        ("kind", jnum(1)), // Type
    ])
}

fn literal_type(token: &Token) -> Option<&'static str> {
    match token {
        Token::IntLiteral(_) => Some("int"),
        Token::FloatLiteral { .. } => Some("double"),
        Token::StringLiteral(_) | Token::RawStringLiteral(_) => Some("string"),
        Token::CharLiteral(_) => Some("char"),
        Token::BoolLiteral(_) => Some("bool"),
        _ => None,
    }
}

/// Type hints for `let`/`var` declarations without an annotation whose
/// initializer has an obvious type (a literal or a `new Type(...)`).
pub fn inlay_hints(text: &str, range: &Range) -> Vec<Json> {
    let tokens = match lexer::tokenize(text) {
        Ok(tokens) => tokens,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if !matches!(tokens[i].token, Token::Let | Token::Var) {
            i += 1;
            continue;
        }
        let name_token = match tokens.get(i + 1) {
            Some(token) if matches!(token.token, Token::Identifier(_)) => token,
            _ => {
                i += 1;
                continue;
            }
        };
        // Scan the declaration header for '=' while noting a type annotation.
        let mut j = i + 2;
        let mut has_type = false;
        while j < tokens.len() {
            match &tokens[j].token {
                Token::Equals => break,
                Token::Semicolon => {
                    j = tokens.len();
                    break;
                }
                Token::Let | Token::Var => {
                    // Malformed declaration; don't attribute a later initializer.
                    j = tokens.len();
                    break;
                }
                Token::Colon => has_type = true,
                _ => {}
            }
            j += 1;
        }
        if !has_type && j < tokens.len() {
            let inferred = tokens.get(j + 1).and_then(|token| match &token.token {
                Token::New => tokens.get(j + 2).and_then(|name| match &name.token {
                    Token::Identifier(name) => Some(name.as_str()),
                    _ => None,
                }),
                other => literal_type(other),
            });
            if let Some(typ) = inferred {
                if let Some(range_of_name) = identifier_range(text, name_token) {
                    if ranges_overlap(&range_of_name, range) {
                        out.push(inlay_hint_json(
                            range_of_name.end_line,
                            range_of_name.end_char,
                            &format!(": {}", typ),
                        ));
                    }
                }
            }
        }
        i = j.max(i + 1);
    }
    out
}


// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

struct Server {
    documents: HashMap<String, String>,
    shutdown_requested: bool,
    /// Workspace roots from `initialize` (`rootUri` and `workspaceFolders`).
    workspace_roots: Vec<PathBuf>,
    /// Modules under the workspace `lib/tt` trees, rebuilt on watched changes.
    module_index: ModuleIndex,
}

impl Server {
    fn new() -> Self {
        Server {
            documents: HashMap::new(),
            shutdown_requested: false,
            workspace_roots: Vec::new(),
            module_index: ModuleIndex::default(),
        }
    }

    fn rebuild_module_index(&mut self) {
        self.module_index = ModuleIndex::from_workspace_roots(&self.workspace_roots);
    }

    /// Every workspace source to search for cross-document work: the open
    /// documents plus the modules imported by `text`.
    fn workspace_sources(&self, text: &str) -> Vec<(String, String)> {
        let mut sources: Vec<(String, String)> = self
            .documents
            .iter()
            .map(|(uri, text)| (uri.clone(), text.clone()))
            .collect();
        let imports = lexer::tokenize(text)
            .map(|tokens| imports_from_tokens(&tokens))
            .unwrap_or_default();
        for import in imports {
            let path = match self.module_index.resolve(&import.path) {
                Some(path) => path,
                None => continue,
            };
            let uri = path_to_uri(&path);
            if sources.iter().any(|(existing, _)| *existing == uri) {
                continue;
            }
            if let Ok(source) = std::fs::read_to_string(&path) {
                sources.push((uri, source));
            }
        }
        sources
    }

    /// Definition target across the workspace: the current document first,
    /// then imported modules / other open documents.
    fn workspace_definition(
        &self,
        uri: &str,
        line: usize,
        character: usize,
    ) -> Option<(String, Range)> {
        let text = self.documents.get(uri)?;
        if let Some(range) = definition(text, line, character) {
            return Some((uri.to_string(), range));
        }
        let name = identifier_name_at(text, line, character)?;
        for (source_uri, source_text) in self.workspace_sources(text) {
            if source_uri == uri {
                continue;
            }
            let (tokens, program) = match parse_program(&source_text) {
                Some(parsed) => parsed,
                None => continue,
            };
            for symbol in collect_symbols(&program) {
                if symbol.name != name {
                    continue;
                }
                if let Some(token) = find_name_token(&tokens, &name, symbol.span) {
                    if let Some(range) = identifier_range(&source_text, token) {
                        return Some((source_uri, range));
                    }
                }
            }
        }
        None
    }

    /// References across the workspace as `(uri, range)` pairs.
    fn workspace_references(
        &self,
        uri: &str,
        line: usize,
        character: usize,
    ) -> Vec<(String, Range)> {
        let text = match self.documents.get(uri) {
            Some(text) => text,
            None => return Vec::new(),
        };
        let name = match identifier_name_at(text, line, character) {
            Some(name) => name,
            None => return Vec::new(),
        };
        let mut out = Vec::new();
        for (source_uri, source_text) in self.workspace_sources(text) {
            if let Ok(tokens) = lexer::tokenize(&source_text) {
                for range in ranges_for_name(&source_text, &tokens, &name) {
                    out.push((source_uri.clone(), range));
                }
            }
        }
        out
    }

    /// Workspace edit renaming every occurrence of the renameable identifier.
    fn workspace_rename(
        &self,
        uri: &str,
        line: usize,
        character: usize,
        new_name: &str,
    ) -> Option<Json> {
        if !is_valid_identifier(new_name) {
            return None;
        }
        let text = self.documents.get(uri)?;
        let name = identifier_name_at(text, line, character)?;
        // Renameable in the current document, or declared somewhere in the
        // workspace (so a usage in another module can be renamed too).
        let renameable = prepare_rename(text, line, character).is_some()
            || self.workspace_sources(text).iter().any(|(_, source)| {
                parse_program(source)
                    .map(|(_, program)| {
                        collect_symbols(&program)
                            .iter()
                            .any(|symbol| symbol.name == name)
                    })
                    .unwrap_or(false)
            });
        if !renameable {
            return None;
        }
        let mut changes: Vec<(String, Json)> = Vec::new();
        for (source_uri, range) in self.workspace_references(uri, line, character) {
            let edit = jobj(vec![
                ("range", range.to_json()),
                ("newText", jstr(new_name)),
            ]);
            match changes.iter_mut().find(|(u, _)| *u == source_uri) {
                Some((_, Json::Array(edits))) => edits.push(edit),
                _ => changes.push((source_uri, Json::Array(vec![edit]))),
            }
        }
        if changes.is_empty() {
            return None;
        }
        Some(jobj(vec![("changes", Json::Object(changes))]))
    }

    fn handle(&mut self, body: &str, writer: &mut impl Write) -> io::Result<bool> {
        let message = match Json::parse(body) {
            Ok(message) => message,
            Err(_) => return Ok(true),
        };
        let method = message.get("method").and_then(Json::as_str).unwrap_or("");
        let id = message.get("id").cloned();
        let params = message.get("params").cloned().unwrap_or(Json::Null);

        match method {
            "initialize" => {
                if let Some(root_uri) = params.get("rootUri").and_then(Json::as_str) {
                    if let Some(path) = uri_to_path(root_uri) {
                        self.workspace_roots.push(path);
                    }
                }
                if let Some(folders) = params.get("workspaceFolders").and_then(Json::as_array) {
                    for folder in folders {
                        if let Some(uri) = folder.get("uri").and_then(Json::as_str) {
                            if let Some(path) = uri_to_path(uri) {
                                if !self.workspace_roots.contains(&path) {
                                    self.workspace_roots.push(path);
                                }
                            }
                        }
                    }
                }
                self.rebuild_module_index();
                let result = jobj(vec![
                    (
                        "capabilities",
                        jobj(vec![
                            (
                                "textDocumentSync",
                                jobj(vec![
                                    ("openClose", Json::Bool(true)),
                                    ("change", jnum(2)),
                                    ("save", Json::Bool(true)),
                                ]),
                            ),
                            ("documentFormattingProvider", Json::Bool(true)),
                            ("hoverProvider", Json::Bool(true)),
                            (
                                "completionProvider",
                                jobj(vec![(
                                    "triggerCharacters",
                                    Json::Array(vec![jstr("."), jstr(":")]),
                                )]),
                            ),
                            ("definitionProvider", Json::Bool(true)),
                            ("documentSymbolProvider", Json::Bool(true)),
                            ("referencesProvider", Json::Bool(true)),
                            (
                                "renameProvider",
                                jobj(vec![("prepareProvider", Json::Bool(true))]),
                            ),
                            ("codeActionProvider", Json::Bool(true)),
                            ("inlayHintProvider", Json::Bool(true)),
                            ("positionEncoding", jstr("utf-16")),
                            (
                                "workspace",
                                jobj(vec![(
                                    "workspaceFolders",
                                    jobj(vec![
                                        ("supported", Json::Bool(true)),
                                        ("changeNotifications", Json::Bool(true)),
                                    ]),
                                )]),
                            ),
                        ]),
                    ),
                    (
                        "serverInfo",
                        jobj(vec![
                            ("name", jstr("trc-lsp")),
                            ("version", jstr(env!("CARGO_PKG_VERSION"))),
                        ]),
                    ),
                ]);
                respond(writer, id, result)?;
            }
            "initialized" => {}
            "shutdown" => {
                self.shutdown_requested = true;
                respond(writer, id, Json::Null)?;
            }
            "exit" => return Ok(false),
            "textDocument/didOpen" => {
                if let Some(doc) = params.get("textDocument") {
                    let uri = doc.get("uri").and_then(Json::as_str).unwrap_or("");
                    let text = doc.get("text").and_then(Json::as_str).unwrap_or("");
                    self.documents.insert(uri.to_string(), text.to_string());
                    self.publish_diagnostics(writer, uri)?;
                }
            }
            "textDocument/didChange" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string();
                if let Some(changes) = params.get("contentChanges").and_then(Json::as_array) {
                    let mut document = self.documents.get(&uri).cloned().unwrap_or_default();
                    for change in changes {
                        let new_text = change.get("text").and_then(Json::as_str).unwrap_or("");
                        match change.get("range") {
                            Some(range) => {
                                let start = range_position(range.get("start"));
                                let end = range_position(range.get("end"));
                                let start_off = position_to_offset(&document, start.0, start.1)
                                    .unwrap_or(document.len());
                                let end_off = position_to_offset(&document, end.0, end.1)
                                    .unwrap_or(document.len());
                                let (a, b) = if start_off <= end_off {
                                    (start_off, end_off)
                                } else {
                                    (end_off, start_off)
                                };
                                document.replace_range(a..b, new_text);
                            }
                            None => document = new_text.to_string(),
                        }
                    }
                    self.documents.insert(uri.clone(), document);
                    self.publish_diagnostics(writer, &uri)?;
                }
            }
            "textDocument/didClose" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_string();
                self.documents.remove(&uri);
                self.publish_diagnostics(writer, &uri)?;
            }
            "textDocument/didSave" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                if let (Some(text), true) = (params.get("text").and_then(Json::as_str), !uri.is_empty())
                {
                    self.documents.insert(uri.to_string(), text.to_string());
                }
                // Saved files may add or remove modules on disk.
                self.rebuild_module_index();
                let uris: Vec<String> = self.documents.keys().cloned().collect();
                for open in uris {
                    self.publish_diagnostics(writer, &open)?;
                }
            }
            "workspace/didChangeWatchedFiles" => {
                self.rebuild_module_index();
                let uris: Vec<String> = self.documents.keys().cloned().collect();
                for open in uris {
                    self.publish_diagnostics(writer, &open)?;
                }
            }
            "textDocument/formatting" => {
                let text = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .and_then(|uri| self.documents.get(uri));
                let edits = text.map(|text| formatting_edits(text)).unwrap_or_default();
                respond(writer, id, Json::Array(edits))?;
            }
            "textDocument/hover" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let (line, character) = range_position(params.get("position"));
                let result = self
                    .documents
                    .get(uri)
                    .and_then(|text| hover(text, line, character))
                    .map(|value| {
                        let value = format!("```titrate\n{}\n```", value);
                        jobj(vec![(
                            "contents",
                            jobj(vec![("kind", jstr("markdown")), ("value", jstr(&value))]),
                        )])
                    })
                    .unwrap_or(Json::Null);
                respond(writer, id, result)?;
            }
            "textDocument/completion" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let (line, character) = range_position(params.get("position"));
                let base_dir = uri_to_path(uri)
                    .and_then(|path| path.parent().map(|parent| parent.to_path_buf()));
                let items = self
                    .documents
                    .get(uri)
                    .map(|text| completion(text, line, character, base_dir.as_deref()))
                    .unwrap_or_default();
                respond(writer, id, Json::Array(items))?;
            }
            "textDocument/definition" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let (line, character) = range_position(params.get("position"));
                let result = self
                    .workspace_definition(uri, line, character)
                    .map(|(target_uri, range)| {
                        jobj(vec![("uri", jstr(&target_uri)), ("range", range.to_json())])
                    })
                    .unwrap_or(Json::Null);
                respond(writer, id, result)?;
            }
            "textDocument/documentSymbol" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let symbols = self
                    .documents
                    .get(uri)
                    .map(|text| document_symbols(text))
                    .unwrap_or_default();
                respond(writer, id, Json::Array(symbols))?;
            }
            "textDocument/references" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let (line, character) = range_position(params.get("position"));
                let locations: Vec<Json> = self
                    .workspace_references(uri, line, character)
                    .into_iter()
                    .map(|(target_uri, range)| {
                        jobj(vec![("uri", jstr(&target_uri)), ("range", range.to_json())])
                    })
                    .collect();
                respond(writer, id, Json::Array(locations))?;
            }
            "textDocument/prepareRename" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let (line, character) = range_position(params.get("position"));
                let result = self
                    .documents
                    .get(uri)
                    .and_then(|text| prepare_rename(text, line, character))
                    .map(|range| range.to_json())
                    .unwrap_or(Json::Null);
                respond(writer, id, result)?;
            }
            "textDocument/rename" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let (line, character) = range_position(params.get("position"));
                let new_name = params.get("newName").and_then(Json::as_str).unwrap_or("");
                let result = self
                    .workspace_rename(uri, line, character, new_name)
                    .unwrap_or(Json::Null);
                respond(writer, id, result)?;
            }
            "textDocument/codeAction" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let range = requested_range(&params);
                let actions = self
                    .documents
                    .get(uri)
                    .map(|text| code_actions(text, uri, &range))
                    .unwrap_or_default();
                respond(writer, id, Json::Array(actions))?;
            }
            "textDocument/inlayHint" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let range = requested_range(&params);
                let hints = self
                    .documents
                    .get(uri)
                    .map(|text| inlay_hints(text, &range))
                    .unwrap_or_default();
                respond(writer, id, Json::Array(hints))?;
            }
            _ => {
                if id.is_some() {
                    respond_error(writer, id, -32601, "method not found")?;
                }
            }
        }
        Ok(true)
    }

    fn publish_diagnostics(&self, writer: &mut impl Write, uri: &str) -> io::Result<()> {
        let diagnostics = match self.documents.get(uri) {
            Some(text) => collect_diagnostics(text),
            None => Vec::new(),
        };
        let params = jobj(vec![
            ("uri", jstr(uri)),
            (
                "diagnostics",
                Json::Array(diagnostics.iter().map(LspDiagnostic::to_json).collect()),
            ),
        ]);
        send_notification(writer, "textDocument/publishDiagnostics", params)
    }
}

/// Range from a JSON `{start, end}` value, or the whole document when absent.
fn requested_range(params: &Json) -> Range {
    match params.get("range") {
        Some(value) => {
            let (start_line, start_char) = range_position(value.get("start"));
            let (end_line, end_char) = range_position(value.get("end"));
            Range {
                start_line,
                start_char,
                end_line,
                end_char,
            }
        }
        None => Range {
            start_line: 0,
            start_char: 0,
            end_line: usize::MAX,
            end_char: usize::MAX,
        },
    }
}

fn range_position(value: Option<&Json>) -> (usize, usize) {
    let value = match value {
        Some(value) => value,
        None => return (0, 0),
    };
    let line = value.get("line").and_then(Json::as_i64).unwrap_or(0).max(0) as usize;
    let character = value
        .get("character")
        .and_then(Json::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    (line, character)
}

fn respond(writer: &mut impl Write, id: Option<Json>, result: Json) -> io::Result<()> {
    let message = jobj(vec![
        ("jsonrpc", jstr("2.0")),
        ("id", id.unwrap_or(Json::Null)),
        ("result", result),
    ]);
    write_message(writer, &message.to_json())
}

fn respond_error(
    writer: &mut impl Write,
    id: Option<Json>,
    code: i64,
    message: &str,
) -> io::Result<()> {
    let body = jobj(vec![
        ("jsonrpc", jstr("2.0")),
        ("id", id.unwrap_or(Json::Null)),
        (
            "error",
            jobj(vec![("code", jnum(code)), ("message", jstr(message))]),
        ),
    ]);
    write_message(writer, &body.to_json())
}

fn send_notification(writer: &mut impl Write, method: &str, params: Json) -> io::Result<()> {
    let message = jobj(vec![
        ("jsonrpc", jstr("2.0")),
        ("method", jstr(method)),
        ("params", params),
    ]);
    write_message(writer, &message.to_json())
}

/// Run the language server on stdio until `exit` (or end of input).
pub fn run() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = Server::new();
    while let Some(body) = read_message(&mut reader)? {
        if !server.handle(&body, &mut writer)? {
            break;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn framing_roundtrip() {
        let mut buffer = Vec::new();
        write_message(&mut buffer, r#"{"a":1}"#).unwrap();
        assert_eq!(
            String::from_utf8(buffer.clone()).unwrap(),
            "Content-Length: 7\r\n\r\n{\"a\":1}"
        );
        let mut reader = io::BufReader::new(Cursor::new(buffer));
        assert_eq!(read_message(&mut reader).unwrap(), Some(r#"{"a":1}"#.to_string()));
        assert_eq!(read_message(&mut reader).unwrap(), None);
    }

    #[test]
    fn framing_uses_byte_length() {
        // "héllo" is 5 characters but 6 bytes in UTF-8.
        let body = "héllo";
        let mut buffer = Vec::new();
        write_message(&mut buffer, body).unwrap();
        assert_eq!(
            String::from_utf8(buffer.clone()).unwrap(),
            format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
        );
        let mut reader = io::BufReader::new(Cursor::new(buffer));
        assert_eq!(read_message(&mut reader).unwrap(), Some(body.to_string()));
    }

    #[test]
    fn framing_rejects_oversized_content_length() {
        // No body is provided: rejection must come from the header alone, before
        // any allocation proportional to Content-Length.
        let header = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE_BYTES + 1);
        let mut reader = io::BufReader::new(Cursor::new(header.into_bytes()));
        let err = read_message(&mut reader).expect_err("oversized message must be rejected");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn json_parses_nested_message() {
        let raw = r#"{"jsonrpc":"2.0","id":7,"method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///a.tr","text":"let x = 1;\n"}}}"#;
        let value = Json::parse(raw).unwrap();
        assert_eq!(value.get("method").and_then(Json::as_str), Some("textDocument/didOpen"));
        assert_eq!(value.get("id").and_then(Json::as_i64), Some(7));
        let text = value
            .get("params")
            .and_then(|p| p.get("textDocument"))
            .and_then(|d| d.get("text"))
            .and_then(Json::as_str);
        assert_eq!(text, Some("let x = 1;\n"));
    }

    #[test]
    fn json_write_read_roundtrip() {
        let raw = r#"{"a":[1,true,null,"x\ny"],"b":{"c":"é"}}"#;
        let value = Json::parse(raw).unwrap();
        let reparsed = Json::parse(&value.to_json()).unwrap();
        assert_eq!(value, reparsed);
    }

    #[test]
    fn json_handles_unicode_escapes() {
        let value = Json::parse(r#""a\u00e9\uD834\uDD1E""#).unwrap();
        assert_eq!(value, Json::String("aé𝄞".to_string()));
    }

    #[test]
    fn position_mapping_roundtrips() {
        let text = "let x = 1;\nlet s = \"héllo 𝄞\";\nlet y = 2;\n";
        let second_line = line_start(text, 1).unwrap();
        // Offset at the start of the emoji: char index is computed on the line.
        let line = line_text(text, 1).unwrap();
        let emoji_char = line.chars().position(|c| c == '𝄞').unwrap();
        let emoji_utf16 = char_to_utf16(line, emoji_char);
        let emoji_byte: usize = line.chars().take(emoji_char).map(|c| c.len_utf8()).sum();
        let offset = second_line + emoji_byte;
        assert_eq!(offset_to_position(text, offset), (1, emoji_utf16));
        assert_eq!(position_to_offset(text, 1, emoji_utf16), Some(offset));
    }

    #[test]
    fn compiler_position_maps_to_utf16() {
        // 'é' is one UTF-16 unit, so a 1-based char column of 3 -> 0-based 2.
        assert_eq!(compiler_pos_to_lsp("héllo\n", 1, 3), (0, 2));
        // A non-BMP character counts as two UTF-16 units.
        let text = "a𝄞b\n";
        assert_eq!(compiler_pos_to_lsp(text, 1, 3), (0, 3));
    }

    #[test]
    fn diagnostics_from_parse_error_use_zero_based_positions() {
        // Missing expression after '=' is a parse error at line 1.
        let text = "let x = ;\n";
        let diagnostics = collect_diagnostics(text);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].line, 0);
        assert!(diagnostics[0].code.starts_with("E1"));
    }

    #[test]
    fn diagnostics_from_semantic_error_are_collected() {
        let text = "public fn main(): void {\n    let y = z;\n}\n";
        let diagnostics = collect_diagnostics(text);
        // Analyzer errors carry no source span today, so the position
        // defaults to the start of the document; the message and code are
        // still published.
        assert!(
            diagnostics
                .iter()
                .any(|d| d.code == crate::errors::SEM_UNDECLARED_IDENTIFIER),
            "expected an undeclared-identifier diagnostic, got {:?}",
            diagnostics
        );
    }

    #[test]
    fn diagnostics_from_lexer_error() {
        let text = "let s = \"unterminated;\n";
        let diagnostics = collect_diagnostics(text);
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].code.starts_with("E0"));
    }

    #[test]
    fn formatting_edit_covers_whole_document() {
        let text = "let x = 1;   \n\tlet y = 2;   \n";
        let edits = formatting_edits(text);
        assert_eq!(edits.len(), 1);
        let edit = &edits[0];
        assert_eq!(
            edit.get("newText").and_then(Json::as_str),
            Some("let x = 1;\n    let y = 2;\n")
        );
        let (end_line, end_character) = offset_to_position(text, text.len());
        let range = edit.get("range").unwrap();
        let end = range.get("end").unwrap();
        assert_eq!(end.get("line").and_then(Json::as_i64), Some(end_line as i64));
        assert_eq!(
            end.get("character").and_then(Json::as_i64),
            Some(end_character as i64)
        );
    }

    #[test]
    fn formatting_no_edit_when_already_formatted() {
        assert!(formatting_edits("let x = 1;\n").is_empty());
    }

    #[test]
    fn hover_on_function_name_shows_signature() {
        let text = "fn add(a: int, b: int): int {\n    return a + b;\n}\n";
        let hover = hover(text, 0, 3).unwrap();
        assert_eq!(hover, "fn add(a: int, b: int): int");
    }

    #[test]
    fn hover_falls_back_to_enclosing_function() {
        let text = "fn add(a: int, b: int): int {\n    return a + b;\n}\n";
        // Cursor over 'a' inside the body.
        let hover = hover(text, 1, 12).unwrap();
        assert_eq!(hover, "fn add(a: int, b: int): int");
    }

    #[test]
    fn hover_on_class_shows_class() {
        let text = "class Point {\n    public double x;\n}\n";
        assert_eq!(hover(text, 0, 7).as_deref(), Some("class Point"));
    }

    #[test]
    fn initialize_shutdown_sequence() {
        let mut server = Server::new();
        let mut out = Vec::new();

        let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        assert!(server.handle(init, &mut out).unwrap());
        let mut reader = io::BufReader::new(Cursor::new(out.clone()));
        let body = read_message(&mut reader).unwrap().unwrap();
        let response = Json::parse(&body).unwrap();
        assert_eq!(response.get("id").and_then(Json::as_i64), Some(1));
        assert!(response.get("result").is_some());

        out.clear();
        let shutdown = r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#;
        assert!(server.handle(shutdown, &mut out).unwrap());
        assert!(server.shutdown_requested);

        let exit = r#"{"jsonrpc":"2.0","method":"exit"}"#;
        assert!(!server.handle(exit, &mut out).unwrap());
    }

    #[test]
    fn did_open_publishes_diagnostics_and_did_close_clears() {
        let mut server = Server::new();
        let mut out = Vec::new();

        let open = r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///a.tr","languageId":"titrate","version":1,"text":"let x = ;\n"}}}"#;
        assert!(server.handle(open, &mut out).unwrap());
        let mut reader = io::BufReader::new(Cursor::new(out.clone()));
        let body = read_message(&mut reader).unwrap().unwrap();
        let notification = Json::parse(&body).unwrap();
        assert_eq!(
            notification.get("method").and_then(Json::as_str),
            Some("textDocument/publishDiagnostics")
        );
        let diagnostics = notification
            .get("params")
            .and_then(|p| p.get("diagnostics"))
            .and_then(Json::as_array)
            .unwrap();
        assert_eq!(diagnostics.len(), 1);

        out.clear();
        let close = r#"{"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":"file:///a.tr"}}}"#;
        assert!(server.handle(close, &mut out).unwrap());
        assert!(!server.documents.contains_key("file:///a.tr"));
    }

    #[test]
    fn did_change_applies_incremental_edit() {
        let mut server = Server::new();
        server
            .documents
            .insert("file:///a.tr".to_string(), "let x = 1;\n".to_string());
        let mut out = Vec::new();
        // Replace "1" with "42".
        let change = r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///a.tr","version":2},"contentChanges":[{"range":{"start":{"line":0,"character":8},"end":{"line":0,"character":9}},"text":"42"}]}}"#;
        assert!(server.handle(change, &mut out).unwrap());
        assert_eq!(server.documents["file:///a.tr"], "let x = 42;\n");
    }

    #[test]
    fn did_change_applies_full_replacement() {
        let mut server = Server::new();
        server
            .documents
            .insert("file:///a.tr".to_string(), "old".to_string());
        let mut out = Vec::new();
        let change = r#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":"file:///a.tr","version":2},"contentChanges":[{"text":"new text\n"}]}}"#;
        assert!(server.handle(change, &mut out).unwrap());
        assert_eq!(server.documents["file:///a.tr"], "new text\n");
    }

    #[test]
    fn unknown_request_returns_error() {
        let mut server = Server::new();
        let mut out = Vec::new();
        let request = r#"{"jsonrpc":"2.0","id":9,"method":"workspace/unknown"}"#;
        assert!(server.handle(request, &mut out).unwrap());
        let mut reader = io::BufReader::new(Cursor::new(out));
        let body = read_message(&mut reader).unwrap().unwrap();
        let response = Json::parse(&body).unwrap();
        let code = response
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Json::as_i64);
        assert_eq!(code, Some(-32601));
    }

    fn labels(items: &[Json]) -> Vec<String> {
        items
            .iter()
            .filter_map(|item| item.get("label").and_then(Json::as_str).map(str::to_string))
            .collect()
    }

    #[test]
    fn completion_lists_parameters_locals_and_declarations() {
        let text = "fn add(a: int, b: int): int {\n    let sum = a + b;\n    return sum;\n}\n";
        let (_, program) = parse_program(text).unwrap();
        let items = completions_from_program(&program, 2);
        let names = labels(&items);
        for expected in ["a", "b", "sum", "add"] {
            assert!(names.contains(&expected.to_string()), "missing {expected} in {names:?}");
        }
    }

    #[test]
    fn completion_excludes_locals_declared_after_cursor() {
        let text = "fn f(): void {\n    let early = 1;\n    let late = 2;\n}\n";
        let (_, program) = parse_program(text).unwrap();
        let names = labels(&completions_from_program(&program, 1));
        assert!(names.contains(&"early".to_string()));
        assert!(!names.contains(&"late".to_string()), "late should not be in {names:?}");
    }

    #[test]
    fn completion_lists_class_fields() {
        let text = "class Point {\n    public double x;\n    public fn norm(): double {\n        return 0.0;\n    }\n}\n";
        let (_, program) = parse_program(text).unwrap();
        let names = labels(&completions_from_program(&program, 3));
        assert!(names.contains(&"x".to_string()), "expected field x in {names:?}");
    }

    #[test]
    fn member_receiver_detects_dot_and_colon_colon() {
        let dot = "let x = String.;\n";
        let tokens = lexer::tokenize(dot).unwrap();
        // Cursor right after the '.' (char 15, 0-based).
        assert_eq!(
            member_receiver_at(dot, &tokens, 0, 15),
            Some("String".to_string())
        );

        let path = "io::println(\"hi\");\n";
        let tokens = lexer::tokenize(path).unwrap();
        // Cursor right after the '::' (char 4, 0-based).
        assert_eq!(member_receiver_at(path, &tokens, 0, 4), Some("io".to_string()));
    }

    #[test]
    fn member_receiver_none_without_separator() {
        let text = "let value = 1;\n";
        let tokens = lexer::tokenize(text).unwrap();
        assert_eq!(member_receiver_at(text, &tokens, 0, 8), None);
    }

    #[test]
    fn member_completions_list_public_members_only() {
        let source = "public class Widget {\n    public fn render(): void {}\n    private fn hidden(): void {}\n    public int size;\n}\npublic fn topLevel(): int { return 1; }\n";
        let names = labels(&member_completions_from_source(source));
        assert!(names.contains(&"render".to_string()));
        assert!(!names.contains(&"hidden".to_string()), "private leaked: {names:?}");
        assert!(names.contains(&"size".to_string()));
        assert!(names.contains(&"topLevel".to_string()));
    }

    #[test]
    fn definition_jumps_to_local_declaration() {
        let text = "fn f(): void {\n    let value = 1;\n    let copy = value;\n}\n";
        // Cursor on the 'value' usage on line 3 (0-based 2).
        let range = definition(text, 2, 18).unwrap();
        assert_eq!((range.start_line, range.start_char), (1, 8));
        assert_eq!(range.end_char, 13);
    }

    #[test]
    fn definition_jumps_to_parameter() {
        let text = "fn add(alpha: int): int {\n    return alpha + 1;\n}\n";
        // Cursor on 'alpha' in the body.
        let range = definition(text, 1, 12).unwrap();
        assert_eq!((range.start_line, range.start_char), (0, 7));
    }

    #[test]
    fn definition_jumps_to_top_level_function() {
        let text = "fn helper(): int {\n    return 1;\n}\nfn main(): void {\n    let x = helper();\n}\n";
        let range = definition(text, 4, 14).unwrap();
        assert_eq!((range.start_line, range.start_char), (0, 3));
    }

    #[test]
    fn definition_returns_none_for_unknown_name() {
        let text = "fn main(): void {\n    let x = missing;\n}\n";
        assert_eq!(definition(text, 1, 12), None);
    }

    #[test]
    fn document_symbols_outline_declarations() {
        let text = "class Point {\n    public double x;\n    public fn norm(): double { return x; }\n}\nfn main(): void {}\n";
        let symbols = document_symbols(text);
        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[0].get("name").and_then(Json::as_str), Some("Point"));
        assert_eq!(symbols[0].get("kind").and_then(Json::as_i64), Some(5));
        let children = symbols[0].get("children").and_then(Json::as_array).unwrap();
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].get("name").and_then(Json::as_str), Some("x"));
        assert_eq!(children[1].get("name").and_then(Json::as_str), Some("norm"));
        assert_eq!(symbols[1].get("name").and_then(Json::as_str), Some("main"));
    }

    #[test]
    fn document_symbols_include_enum_variants() {
        let text = "enum Color {\n    Red,\n    Green\n}\n";
        let symbols = document_symbols(text);
        assert_eq!(symbols.len(), 1);
        let children = symbols[0].get("children").and_then(Json::as_array).unwrap();
        assert_eq!(children.len(), 2);
        assert_eq!(children[1].get("name").and_then(Json::as_str), Some("Green"));
    }

    #[test]
    fn references_finds_every_occurrence() {
        let text = "fn f(): void {\n    let value = 1;\n    let copy = value;\n}\n";
        // Cursor on 'value' at its declaration.
        let ranges = references(text, 1, 8);
        assert_eq!(ranges.len(), 2);
        assert_eq!((ranges[0].start_line, ranges[0].start_char), (1, 8));
        assert_eq!((ranges[1].start_line, ranges[1].start_char), (2, 15));
    }

    /// Build a temp workspace with `lib/tt/demo/Widget.tr` and return its root.
    fn temp_workspace(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("trc-lsp-{}-{}", name, std::process::id()));
        let module_dir = root.join("lib").join("tt").join("demo");
        std::fs::create_dir_all(&module_dir).unwrap();
        std::fs::write(
            module_dir.join("Widget.tr"),
            "public class Widget {\n    public fn spin(): void {}\n}\n",
        )
        .unwrap();
        root
    }

    #[test]
    fn resolve_module_prefers_import_path() {
        let root = temp_workspace("resolve-import");
        let stdlib = find_stdlib_root(&root.join("src")).unwrap();
        let imports = vec![ast::Import {
            path: vec!["tt".into(), "demo".into(), "Widget".into()],
            glob: false,
            span: ast::Span::unknown(),
        }];
        let resolved = resolve_module(&stdlib, "Widget", &imports).unwrap();
        assert!(resolved.ends_with("Widget.tr"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn resolve_module_falls_back_to_file_stem_case_insensitively() {
        let root = temp_workspace("resolve-stem");
        let stdlib = find_stdlib_root(&root.join("src")).unwrap();
        let resolved = resolve_module(&stdlib, "widget", &[]).unwrap();
        assert!(resolved.ends_with("Widget.tr"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn completion_after_dot_reads_stdlib_module() {
        let root = temp_workspace("completion-dot");
        let text = "Widget.\n";
        let names = labels(&completion(text, 0, 7, Some(&root.join("src"))));
        assert!(names.contains(&"spin".to_string()), "expected spin in {names:?}");
        std::fs::remove_dir_all(&root).ok();
    }

    fn full_range() -> Range {
        Range {
            start_line: 0,
            start_char: 0,
            end_line: usize::MAX,
            end_char: usize::MAX,
        }
    }

    #[test]
    fn initialize_advertises_rename_code_action_and_inlay_hints() {
        let mut server = Server::new();
        let mut out = Vec::new();
        let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        assert!(server.handle(init, &mut out).unwrap());
        let mut reader = io::BufReader::new(Cursor::new(out));
        let body = read_message(&mut reader).unwrap().unwrap();
        let response = Json::parse(&body).unwrap();
        let caps = response
            .get("result")
            .and_then(|r| r.get("capabilities"))
            .unwrap();
        let rename = caps.get("renameProvider").unwrap();
        assert_eq!(rename.get("prepareProvider"), Some(&Json::Bool(true)));
        assert_eq!(caps.get("codeActionProvider"), Some(&Json::Bool(true)));
        assert_eq!(caps.get("inlayHintProvider"), Some(&Json::Bool(true)));
    }

    #[test]
    fn prepare_rename_accepts_locals_and_parameters() {
        let text = "fn f(alpha: int): void {\n    let value = 1;\n    let copy = value;\n}\n";
        // Local declaration and a parameter are renameable.
        assert!(prepare_rename(text, 1, 8).is_some());
        assert!(prepare_rename(text, 0, 8).is_some());
    }

    #[test]
    fn prepare_rename_accepts_top_level_declaration() {
        let text = "fn helper(): int {\n    return 1;\n}\nfn main(): void {\n    let x = helper();\n}\n";
        // Usage of the top-level function on line 4.
        assert!(prepare_rename(text, 4, 13).is_some());
    }

    #[test]
    fn prepare_rename_rejects_unknown_identifier() {
        let text = "fn f(): void {\n    let x = missing;\n}\n";
        assert_eq!(prepare_rename(text, 1, 12), None);
    }

    #[test]
    fn rename_returns_every_occurrence() {
        let text = "fn f(): void {\n    let value = 1;\n    let copy = value;\n}\n";
        let ranges = rename(text, 1, 8, "renamed").unwrap();
        assert_eq!(ranges.len(), 2);
        assert_eq!((ranges[0].start_line, ranges[0].start_char), (1, 8));
        assert_eq!((ranges[1].start_line, ranges[1].start_char), (2, 15));
    }

    #[test]
    fn rename_rejects_invalid_identifier() {
        let text = "fn f(): void {\n    let value = 1;\n}\n";
        assert!(rename(text, 1, 8, "let").is_none());
        assert!(rename(text, 1, 8, "1bad").is_none());
        assert!(rename(text, 1, 8, "good_name").is_some());
    }

    #[test]
    fn code_action_inserts_missing_semicolon() {
        let text = "let x = 1\nlet y = 2;\n";
        let actions = code_actions(text, "file:///a.tr", &full_range());
        assert_eq!(actions.len(), 1);
        let action = &actions[0];
        assert_eq!(action.get("kind").and_then(Json::as_str), Some("quickfix"));
        let edits = action
            .get("edit")
            .and_then(|e| e.get("changes"))
            .and_then(|c| c.get("file:///a.tr"))
            .and_then(Json::as_array)
            .unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].get("newText").and_then(Json::as_str), Some(";"));
        let start = edits[0].get("range").and_then(|r| r.get("start")).unwrap();
        assert_eq!(start.get("line").and_then(Json::as_i64), Some(0));
        assert_eq!(start.get("character").and_then(Json::as_i64), Some(9));
    }

    #[test]
    fn code_action_skips_unfixable_diagnostics() {
        let text = "let x = ;\n";
        assert!(code_actions(text, "file:///a.tr", &full_range()).is_empty());
    }

    #[test]
    fn inlay_hints_infer_literal_types() {
        let text = "fn f(): void {\n    let count = 42;\n    let name = \"x\";\n    let ok = true;\n    let ratio = 1.5;\n}\n";
        let hints = inlay_hints(text, &full_range());
        let labels: Vec<&str> = hints
            .iter()
            .filter_map(|h| h.get("label").and_then(Json::as_str))
            .collect();
        assert_eq!(labels, vec![": int", ": string", ": bool", ": double"]);
        // Hint sits at the end of the declared name.
        let position = hints[0].get("position").unwrap();
        assert_eq!(position.get("line").and_then(Json::as_i64), Some(1));
        assert_eq!(position.get("character").and_then(Json::as_i64), Some(13));
    }

    #[test]
    fn inlay_hint_for_constructor() {
        let text = "fn f(): void {\n    let p = new Point(1.0, 2.0);\n}\n";
        let hints = inlay_hints(text, &full_range());
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].get("label").and_then(Json::as_str), Some(": Point"));
    }

    #[test]
    fn inlay_hint_skips_explicit_type_and_non_literal() {
        let text = "fn f(): void {\n    let a: int = 1;\n    let b = other;\n}\n";
        assert!(inlay_hints(text, &full_range()).is_empty());
    }

    #[test]
    fn inlay_hints_respect_range() {
        let text = "fn f(): void {\n    let a = 1;\n    let b = 2;\n}\n";
        let range = Range {
            start_line: 2,
            start_char: 0,
            end_line: 2,
            end_char: 30,
        };
        let hints = inlay_hints(text, &range);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].get("label").and_then(Json::as_str), Some(": int"));
    }

    #[test]
    fn rename_request_returns_workspace_edit() {        let mut server = Server::new();
        server.documents.insert(
            "file:///a.tr".to_string(),
            "fn f(): void {\n    let value = 1;\n    let copy = value;\n}\n".to_string(),
        );
        let mut out = Vec::new();
        let request = r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/rename","params":{"textDocument":{"uri":"file:///a.tr"},"position":{"line":2,"character":18},"newName":"renamed"}}"#;
        assert!(server.handle(request, &mut out).unwrap());
        let mut reader = io::BufReader::new(Cursor::new(out));
        let body = read_message(&mut reader).unwrap().unwrap();
        let response = Json::parse(&body).unwrap();
        let edits = response
            .get("result")
            .and_then(|r| r.get("changes"))
            .and_then(|c| c.get("file:///a.tr"))
            .and_then(Json::as_array)
            .unwrap();
        assert_eq!(edits.len(), 2);
        assert_eq!(
            edits[0].get("newText").and_then(Json::as_str),
            Some("renamed")
        );
    }

    fn initialize_server(server: &mut Server, root: &Path) {
        let mut out = Vec::new();
        let init = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"rootUri":"{}"}}}}"#,
            path_to_uri(root)
        );
        server.handle(&init, &mut out).unwrap();
        assert!(!out.is_empty());
    }

    fn read_one(out: &[u8]) -> Json {
        let mut reader = io::BufReader::new(Cursor::new(out.to_vec()));
        let body = read_message(&mut reader).unwrap().unwrap();
        Json::parse(&body).unwrap()
    }

    #[test]
    fn module_index_resolves_import_paths_and_stems() {
        let root = temp_workspace("index");
        let index = ModuleIndex::from_workspace_roots(&[root.clone()]);
        let imported = index
            .resolve(&["tt".into(), "demo".into(), "Widget".into()])
            .unwrap();
        assert!(imported.ends_with("Widget.tr"));
        assert_eq!(index.resolve(&["demo".into(), "Widget".into()]), Some(imported.clone()));
        // Case-insensitive file-stem fallback.
        assert_eq!(index.resolve(&["widget".into()]), Some(imported));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn initialize_reads_workspace_folders() {
        let root = temp_workspace("folders");
        let mut server = Server::new();
        let mut out = Vec::new();
        let init = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"workspaceFolders":[{{"uri":"{}","name":"ws"}}]}}}}"#,
            path_to_uri(&root)
        );
        server.handle(&init, &mut out).unwrap();
        assert_eq!(server.workspace_roots, vec![root.clone()]);
        assert!(server
            .module_index
            .resolve(&["tt".into(), "demo".into(), "Widget".into()])
            .is_some());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn definition_jumps_into_imported_module() {
        let root = temp_workspace("definition-module");
        let mut server = Server::new();
        initialize_server(&mut server, &root);
        server.documents.insert(
            "file:///main.tr".to_string(),
            "import tt::demo::Widget;\nfn main(): void {\n    let w = new Widget();\n}\n".to_string(),
        );
        let mut out = Vec::new();
        let request = r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/definition","params":{"textDocument":{"uri":"file:///main.tr"},"position":{"line":2,"character":17}}}"#;
        server.handle(request, &mut out).unwrap();
        let response = read_one(&out);
        let result = response.get("result").unwrap();
        let target = result.get("uri").and_then(Json::as_str).unwrap();
        assert!(target.ends_with("Widget.tr"), "unexpected uri {target}");
        let start = result
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|s| s.get("line"))
            .and_then(Json::as_i64);
        assert_eq!(start, Some(0));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn references_span_open_documents() {
        let mut server = Server::new();
        server.documents.insert(
            "file:///a.tr".to_string(),
            "fn helper(): int {\n    return 1;\n}\n".to_string(),
        );
        server.documents.insert(
            "file:///b.tr".to_string(),
            "fn main(): void {\n    let x = helper();\n}\n".to_string(),
        );
        let mut out = Vec::new();
        let request = r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/references","params":{"textDocument":{"uri":"file:///b.tr"},"position":{"line":1,"character":14}}}"#;
        server.handle(request, &mut out).unwrap();
        let response = read_one(&out);
        let locations = response
            .get("result")
            .and_then(Json::as_array)
            .unwrap()
            .iter()
            .filter_map(|l| l.get("uri").and_then(Json::as_str))
            .collect::<Vec<_>>();
        assert!(locations.contains(&"file:///a.tr"), "missing a.tr in {locations:?}");
        assert!(locations.contains(&"file:///b.tr"), "missing b.tr in {locations:?}");
    }

    #[test]
    fn rename_spans_open_documents() {
        let mut server = Server::new();
        server.documents.insert(
            "file:///a.tr".to_string(),
            "fn helper(): int {\n    return 1;\n}\n".to_string(),
        );
        server.documents.insert(
            "file:///b.tr".to_string(),
            "fn main(): void {\n    let x = helper();\n}\n".to_string(),
        );
        let mut out = Vec::new();
        let request = r#"{"jsonrpc":"2.0","id":4,"method":"textDocument/rename","params":{"textDocument":{"uri":"file:///b.tr"},"position":{"line":1,"character":14},"newName":"assist"}}"#;
        server.handle(request, &mut out).unwrap();
        let response = read_one(&out);
        let changes = response
            .get("result")
            .and_then(|r| r.get("changes"))
            .and_then(|c| match c {
                Json::Object(entries) => Some(entries),
                _ => None,
            })
            .unwrap();
        let uris: Vec<&str> = changes.iter().map(|(uri, _)| uri.as_str()).collect();
        assert!(uris.contains(&"file:///a.tr"), "missing a.tr in {uris:?}");
        assert!(uris.contains(&"file:///b.tr"), "missing b.tr in {uris:?}");
    }

    #[test]
    fn watched_file_change_rebuilds_index_and_republishes() {
        let root = temp_workspace("watched");
        let mut server = Server::new();
        initialize_server(&mut server, &root);
        let extra = root.join("lib").join("tt").join("demo").join("Extra.tr");
        std::fs::write(&extra, "public class Extra {}\n").unwrap();
        let import = vec!["tt".to_string(), "demo".to_string(), "Extra".to_string()];
        assert!(server.module_index.resolve(&import).is_none());
        server
            .documents
            .insert("file:///a.tr".to_string(), "let x = 1;\n".to_string());
        let mut out = Vec::new();
        let notification = format!(
            r#"{{"jsonrpc":"2.0","method":"workspace/didChangeWatchedFiles","params":{{"changes":[{{"uri":"{}","type":2}}]}}}}"#,
            path_to_uri(&extra)
        );
        server.handle(&notification, &mut out).unwrap();
        assert!(server.module_index.resolve(&import).is_some());
        let message = read_one(&out);
        assert_eq!(
            message.get("method").and_then(Json::as_str),
            Some("textDocument/publishDiagnostics")
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn did_save_refreshes_module_index() {
        let root = temp_workspace("save");
        let mut server = Server::new();
        initialize_server(&mut server, &root);
        let saved = root.join("lib").join("tt").join("demo").join("Saved.tr");
        std::fs::write(&saved, "public class Saved {}\n").unwrap();
        let import = vec!["tt".to_string(), "demo".to_string(), "Saved".to_string()];
        assert!(server.module_index.resolve(&import).is_none());
        let mut out = Vec::new();
        let save = r#"{"jsonrpc":"2.0","method":"textDocument/didSave","params":{"textDocument":{"uri":"file:///a.tr"}}}"#;
        server.handle(save, &mut out).unwrap();
        assert!(server.module_index.resolve(&import).is_some());
        std::fs::remove_dir_all(&root).ok();
    }
}


