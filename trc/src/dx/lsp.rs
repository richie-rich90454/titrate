//! Minimal Language Server Protocol implementation (`trc lsp`).
//!
//! Speaks LSP over stdio using JSON-RPC with `Content-Length` framing. The
//! protocol surface is intentionally small:
//!
//! * lifecycle: `initialize`, `initialized`, `shutdown`, `exit`
//! * documents: `textDocument/didOpen`, `didChange`, `didClose`
//! * features: `textDocument/publishDiagnostics`, `textDocument/formatting`,
//!   `textDocument/hover`
//!
//! Diagnostics come from the real compiler pipeline (lexer → parser →
//! analyzer), formatting reuses [`crate::dx::fmt`], and hover shows the
//! signature of the declaration under the cursor (falling back to the
//! enclosing function).
//!
//! No JSON crate is used: the parser and writer below are a small,
//! dependency-free subset of JSON sufficient for LSP messages.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};

use crate::ast::{self, Declaration};
use crate::diagnostics::Diagnostic;
use crate::dx::fmt;
use crate::lexer::{self, Token};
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
// Server
// ---------------------------------------------------------------------------

struct Server {
    documents: HashMap<String, String>,
    shutdown_requested: bool,
}

impl Server {
    fn new() -> Self {
        Server {
            documents: HashMap::new(),
            shutdown_requested: false,
        }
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
                let result = jobj(vec![
                    (
                        "capabilities",
                        jobj(vec![
                            (
                                "textDocumentSync",
                                jobj(vec![("openClose", Json::Bool(true)), ("change", jnum(2))]),
                            ),
                            ("documentFormattingProvider", Json::Bool(true)),
                            ("hoverProvider", Json::Bool(true)),
                            ("positionEncoding", jstr("utf-16")),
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
}
