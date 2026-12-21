//! Line-oriented interactive REPL for Titrate source.
//!
//! The session keeps every accepted snippet and replays the whole history on
//! each evaluation against a fresh [`bytecode::Vm`], then reports only the
//! output lines that are new. Replaying rebuilds all state from scratch, so
//! functions, classes and variables defined earlier stay visible later without
//! reaching into VM internals:
//!
//! * declaration snippets (functions, classes, enums, interfaces, imports) are
//!   emitted at the top level of the replayed program,
//! * statement snippets (including `let`/`var`/`const`) run inside a synthetic
//!   `__repl_main` body, in input order.
//!
//! Known limits of replay (inherent to the approach):
//!
//! * side effects (file writes, `io::readLine`, randomness, network) run again
//!   on every replay,
//! * functions cannot close over session variables declared as statements,
//! * cost grows quadratically with the number of accepted snippets.
//!
//! The evaluate logic lives in [`ReplSession`] and is independent of stdin, so
//! it is unit-testable; [`run`] is the thin terminal driver.

use std::path::PathBuf;

use crate::{ast, bytecode, lexer, parser};

const HELP: &str = "\
Commands:
  :help          Show this help
  :quit, :q      Leave the REPL
  :clear         Forget all definitions and start fresh
  :load <file>   Run a .tr file into the session
Enter Titrate statements or expressions. Expressions print their value.
Unclosed braces, parentheses or brackets continue on the next line.";

/// Why a replay failed: either the accumulated source did not compile, or the
/// VM stopped while running it.
enum Failure {
    Compile(String),
    Runtime(String),
}

impl Failure {
    fn message(&self) -> &str {
        match self {
            Failure::Compile(m) | Failure::Runtime(m) => m,
        }
    }
}

/// How an input snippet is placed into the replayed program.
enum SnippetKind {
    /// Top-level declaration(s), with whether the snippet defines `main`.
    Declaration { has_main: bool },
    /// Statements, evaluated inside the synthetic `__repl_main` body.
    Statement,
}

/// A persistent Titrate evaluation session.
///
/// Each accepted snippet is appended to the history and replayed on the next
/// evaluation. The struct owns no VM between calls: state is the source
/// history, which is what makes the session reproducible and testable.
pub struct ReplSession {
    /// Top-level declarations, in input order.
    declarations: Vec<String>,
    /// Statement snippets, in input order.
    statements: Vec<String>,
    /// Output lines produced by the last successful replay.
    committed_output: usize,
    /// Buffered lines of an incomplete (multi-line) entry.
    pending: String,
    /// Set once a declaration snippet defined `main`.
    declares_main: bool,
    /// Directory used to resolve `import` paths.
    root: PathBuf,
    /// Set by `:quit`; the driver stops when this is true.
    quit: bool,
}

impl ReplSession {
    /// Create an empty session resolving imports relative to `root`.
    pub fn new(root: PathBuf) -> Self {
        ReplSession {
            declarations: Vec::new(),
            statements: Vec::new(),
            committed_output: 0,
            pending: String::new(),
            declares_main: false,
            root,
            quit: false,
        }
    }

    /// Prompt to show before reading the next line: a continuation prompt
    /// while a multi-line entry is open, otherwise the primary prompt.
    pub fn prompt(&self) -> &'static str {
        if self.pending.is_empty() { "tr> " } else { "... " }
    }

    /// Whether `:quit` has been entered.
    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Evaluate one input line.
    ///
    /// Returns `Ok(Some(text))` with the new output, `Ok(None)` when there is
    /// nothing to print (empty line, incomplete multi-line entry, or a silent
    /// statement), and `Err(message)` for a compile or runtime error. Errors do
    /// not enter the history, so the session keeps its previous state.
    pub fn eval_line(&mut self, line: &str) -> Result<Option<String>, String> {
        // Commands are only recognised when no multi-line entry is open.
        if self.pending.is_empty() && line.trim_start().starts_with(':') {
            return self.handle_command(line.trim());
        }

        if !self.pending.is_empty() {
            self.pending.push('\n');
        }
        self.pending.push_str(line);
        if !is_complete(&self.pending) {
            return Ok(None);
        }
        let snippet = std::mem::take(&mut self.pending);
        self.eval_snippet(&snippet)
    }

    fn handle_command(&mut self, line: &str) -> Result<Option<String>, String> {
        let (name, rest) = match line.split_once(char::is_whitespace) {
            Some((name, rest)) => (name, rest.trim()),
            None => (line, ""),
        };
        match name {
            ":help" => Ok(Some(HELP.to_string())),
            ":quit" | ":q" => {
                self.quit = true;
                Ok(None)
            }
            ":clear" => {
                self.reset();
                Ok(Some("Session cleared.".to_string()))
            }
            ":load" => {
                if rest.is_empty() {
                    return Ok(Some("usage: :load <file>".to_string()));
                }
                let source = std::fs::read_to_string(rest)
                    .map_err(|e| format!("cannot read '{}': {}", rest, e))?;
                self.eval_source(&source)
            }
            _ => Ok(Some(format!(
                "Unknown command '{}'. Type :help for help.",
                name
            ))),
        }
    }

    /// Feed a whole source file through the session one line at a time, so each
    /// construct is classified (and multi-line bodies buffered) as if typed.
    fn eval_source(&mut self, source: &str) -> Result<Option<String>, String> {
        let mut output = Vec::new();
        for line in source.lines() {
            if let Some(text) = self.eval_line(line)? {
                output.push(text);
            }
            if self.quit {
                break;
            }
        }
        if output.is_empty() {
            Ok(None)
        } else {
            Ok(Some(output.join("\n")))
        }
    }

    /// Forget all definitions and buffered input.
    fn reset(&mut self) {
        self.declarations.clear();
        self.statements.clear();
        self.committed_output = 0;
        self.pending.clear();
        self.declares_main = false;
    }

    fn eval_snippet(&mut self, snippet: &str) -> Result<Option<String>, String> {
        let snippet = snippet.trim();
        if snippet.is_empty() {
            return Ok(None);
        }

        match classify(snippet) {
            SnippetKind::Declaration { has_main } => {
                let mut declarations = self.declarations.clone();
                declarations.push(snippet.to_string());
                let has_main = self.declares_main || has_main;
                match self.run_source(&declarations, &self.statements, has_main) {
                    Ok(output) => {
                        self.declarations.push(snippet.to_string());
                        self.declares_main = has_main;
                        Ok(self.commit(&output))
                    }
                    Err(failure) => Err(self.report(failure)),
                }
            }
            SnippetKind::Statement => {
                // A bare expression prints its value via `io::println`, which
                // accepts every runtime type. If that does not compile, fall
                // back to evaluating the expression without printing it.
                if let Some(expr) = single_expression(snippet) {
                    let wrapped = format!("io::println({});", expr);
                    let mut statements = self.statements.clone();
                    statements.push(wrapped.clone());
                    match self.run_source(&self.declarations, &statements, self.declares_main) {
                        Ok(output) => {
                            self.statements.push(wrapped);
                            return Ok(self.commit(&output));
                        }
                        Err(Failure::Compile(wrapped_error)) => {
                            // Some expressions cannot be printed (for example a
                            // value of a type `println` rejects). Retry without
                            // the wrapper, but keep the wrapped error if that
                            // also fails: it is the more precise diagnostic.
                            let mut plain = self.statements.clone();
                            plain.push(snippet.to_string());
                            match self.run_source(&self.declarations, &plain, self.declares_main) {
                                Ok(output) => {
                                    self.statements.push(snippet.to_string());
                                    return Ok(self.commit(&output));
                                }
                                Err(_) => {
                                    return Err(self.report(Failure::Compile(wrapped_error)));
                                }
                            }
                        }
                        Err(failure) => return Err(self.report(failure)),
                    }
                }

                let mut statements = self.statements.clone();
                statements.push(snippet.to_string());
                match self.run_source(&self.declarations, &statements, self.declares_main) {
                    Ok(output) => {
                        self.statements.push(snippet.to_string());
                        Ok(self.commit(&output))
                    }
                    Err(failure) => Err(self.report(failure)),
                }
            }
        }
    }

    /// Compile and run the replayed program, returning the VM's captured
    /// output lines.
    fn run_source(
        &self,
        declarations: &[String],
        statements: &[String],
        has_main: bool,
    ) -> Result<Vec<String>, Failure> {
        let source = build_source(declarations, statements, has_main);
        let tokens = lexer::tokenize(&source).map_err(Failure::Compile)?;
        let program = parser::parse(tokens).map_err(Failure::Compile)?;

        let mut compiler = bytecode::Compiler::new();
        let compiled = if program.imports.is_empty() {
            compiler.compile(&program)
        } else {
            compiler.compile_with_modules(&program, &self.root)
        }
        .map_err(Failure::Compile)?;

        let mut vm = bytecode::Vm::new();
        vm.load_program(compiled);
        vm.run().map_err(Failure::Runtime)?;
        Ok(vm.output)
    }

    /// Turn a failure into a message, resetting the session on a fatal VM error
    /// (step/heap/wall-time budget) so a dead session cannot loop forever.
    fn report(&mut self, failure: Failure) -> String {
        let message = failure.message().to_string();
        if matches!(failure, Failure::Runtime(_)) && is_fatal(&message) {
            self.reset();
        }
        message
    }

    /// Record the output of a successful replay and return only the new lines.
    fn commit(&mut self, output: &[String]) -> Option<String> {
        let new_lines = output
            .get(self.committed_output..)
            .unwrap_or(&[])
            .to_vec();
        self.committed_output = output.len();
        if new_lines.is_empty() {
            None
        } else {
            Some(new_lines.join("\n"))
        }
    }
}

/// Assemble the replayed program: declarations, then a `__repl_main` body
/// holding the statements, then a `main` trampoline unless the user defined
/// `main` themselves.
fn build_source(declarations: &[String], statements: &[String], has_main: bool) -> String {
    let mut source = String::new();
    for declaration in declarations {
        source.push_str(declaration);
        source.push('\n');
    }
    source.push_str("public fn __repl_main(): void {\n");
    for statement in statements {
        source.push_str(statement);
        source.push('\n');
    }
    source.push_str("}\n");
    if !has_main {
        source.push_str("public fn main(): void { __repl_main(); }\n");
    }
    source
}

fn parse_program(source: &str) -> Result<ast::Program, String> {
    let tokens = lexer::tokenize(source)?;
    parser::parse(tokens)
}

/// Classify a snippet: anything with a function/class/enum/interface (or an
/// import) is a declaration; everything else, including `let`/`var`/`const`,
/// is a statement so that it keeps its position relative to other statements.
fn classify(snippet: &str) -> SnippetKind {
    if let Ok(program) = parse_program(snippet) {
        let has_item = !program.imports.is_empty()
            || program.declarations.iter().any(|decl| {
                !matches!(
                    decl,
                    ast::Declaration::VarDecl(_) | ast::Declaration::ConstDecl(_)
                )
            });
        if has_item {
            let has_main = program.declarations.iter().any(
                |decl| matches!(decl, ast::Declaration::Function(f) if f.name == "main"),
            );
            return SnippetKind::Declaration { has_main };
        }
    }
    SnippetKind::Statement
}

/// If `snippet` is exactly one expression statement, return its source with a
/// trailing semicolon removed so it can be wrapped in a call.
fn single_expression(snippet: &str) -> Option<String> {
    // The probe adds a `;` so an expression without one is still a complete
    // statement and the parser reaches the closing brace.
    let body = strip_trailing_semicolon(snippet);
    let wrapped = format!("fn __probe(): void {{\n{};\n}}", body);
    let program = parse_program(&wrapped).ok()?;
    let function = match program.declarations.as_slice() {
        [ast::Declaration::Function(function)] => function,
        _ => return None,
    };
    match function.body.as_slice() {
        // Assignments are statements in spirit: do not echo their value.
        [ast::Stmt::Expr(ast::Expr::Assign(..))] => None,
        [ast::Stmt::Expr(_)] => Some(body.to_string()),
        _ => None,
    }
}

fn strip_trailing_semicolon(source: &str) -> &str {
    let trimmed = source.trim_end();
    match trimmed.strip_suffix(';') {
        Some(head) => head.trim_end(),
        None => trimmed,
    }
}

/// Whether `source` is a complete entry: every `{`/`(`/`[` is closed and no
/// block comment is left open. String and character literals and comments are
/// skipped so braces inside them do not count.
fn is_complete(source: &str) -> bool {
    let mut depth: i32 = 0;
    let mut block_comment = false;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if block_comment {
            if c == '*' && chars.peek() == Some(&'/') {
                chars.next();
                block_comment = false;
            }
            continue;
        }
        match c {
            '"' => {
                while let Some(n) = chars.next() {
                    if n == '\\' {
                        chars.next();
                    } else if n == '"' {
                        break;
                    }
                }
            }
            '\'' => {
                while let Some(n) = chars.next() {
                    if n == '\\' {
                        chars.next();
                    } else if n == '\'' {
                        break;
                    }
                }
            }
            '/' => match chars.peek() {
                Some('/') => {
                    for n in chars.by_ref() {
                        if n == '\n' {
                            break;
                        }
                    }
                }
                Some('*') => {
                    chars.next();
                    block_comment = true;
                }
                _ => {}
            },
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            _ => {}
        }
    }
    depth <= 0 && !block_comment
}

/// Whether a runtime error is a fatal budget exhaustion that should reset the
/// session instead of being retried on the next line.
fn is_fatal(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("step limit")
        || lower.contains("heap budget")
        || lower.contains("output budget")
        || lower.contains("wall time")
        || lower.contains("stack overflow")
        || lower.contains("call depth")
}

/// Run the interactive REPL on stdin/stdout until `:quit` or end of input.
///
/// The prompt is only printed when stdin is a terminal, so piping a script of
/// lines produces clean output.
pub fn run() {
    use std::io::{self, BufRead, IsTerminal, Write};

    let interactive = io::stdin().is_terminal();
    let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut session = ReplSession::new(root);

    if interactive {
        println!("Titrate REPL - type :help for commands, :quit to exit");
    }

    let stdin = io::stdin();
    let mut input = stdin.lock();
    loop {
        if interactive {
            print!("{}", session.prompt());
            let _ = io::stdout().flush();
        }
        let mut buffer = String::new();
        match input.read_line(&mut buffer) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                eprintln!("error: cannot read input: {}", e);
                break;
            }
        }
        let line = buffer.trim_end_matches(['\r', '\n']);
        match session.eval_line(line) {
            Ok(Some(output)) => println!("{}", output),
            Ok(None) => {}
            Err(message) => eprintln!("error: {}", message),
        }
        if session.should_quit() {
            break;
        }
    }
    if !session.pending.is_empty() && interactive {
        eprintln!("note: incomplete input discarded at end of input");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> ReplSession {
        ReplSession::new(PathBuf::from("."))
    }

    fn eval(session: &mut ReplSession, line: &str) -> Option<String> {
        session.eval_line(line).expect("line should evaluate")
    }

    #[test]
    fn expression_prints_value() {
        let mut s = session();
        assert_eq!(eval(&mut s, "1 + 2"), Some("3".to_string()));
        assert_eq!(eval(&mut s, "\"hi\" + \" there\""), Some("hi there".to_string()));
    }

    #[test]
    fn variables_persist_across_lines() {
        let mut s = session();
        assert_eq!(eval(&mut s, "let x = 40;"), None);
        assert_eq!(eval(&mut s, "x + 2"), Some("42".to_string()));
        assert_eq!(eval(&mut s, "x = x + 1;"), None);
        assert_eq!(eval(&mut s, "x"), Some("41".to_string()));
    }

    #[test]
    fn functions_and_classes_persist() {
        let mut s = session();
        assert_eq!(eval(&mut s, "fn double(v: int): int { return v * 2; }"), None);
        assert_eq!(eval(&mut s, "double(21)"), Some("42".to_string()));

        assert_eq!(
            eval(
                &mut s,
                "class Counter { public int n; public fn init() { this.n = 0; } \
                 public fn bump(): int { this.n++; return this.n; } }"
            ),
            None
        );
        assert_eq!(eval(&mut s, "let c = new Counter();"), None);
        assert_eq!(eval(&mut s, "c.bump()"), Some("1".to_string()));
        assert_eq!(eval(&mut s, "c.bump()"), Some("2".to_string()));
    }

    #[test]
    fn multi_line_input_waits_for_closing_brace() {
        let mut s = session();
        assert_eq!(eval(&mut s, "fn add(a: int, b: int): int {"), None);
        assert_eq!(s.prompt(), "... ");
        assert_eq!(eval(&mut s, "  return a + b;"), None);
        assert_eq!(eval(&mut s, "}"), None);
        assert_eq!(s.prompt(), "tr> ");
        assert_eq!(eval(&mut s, "add(2, 3)"), Some("5".to_string()));
    }

    #[test]
    fn errors_do_not_break_the_session() {
        let mut s = session();
        assert_eq!(eval(&mut s, "let keep = 7;"), None);
        assert!(s.eval_line("let broken = ;").is_err());
        assert_eq!(eval(&mut s, "keep"), Some("7".to_string()));
    }

    #[test]
    fn clear_forgets_definitions() {
        let mut s = session();
        assert_eq!(eval(&mut s, "let x = 1;"), None);
        assert_eq!(eval(&mut s, ":clear"), Some("Session cleared.".to_string()));
        assert!(s.eval_line("x").is_err());
    }

    #[test]
    fn help_and_quit_commands() {
        let mut s = session();
        assert!(eval(&mut s, ":help").unwrap().contains(":load"));
        assert!(!s.should_quit());
        assert_eq!(eval(&mut s, ":q"), None);
        assert!(s.should_quit());
    }

    #[test]
    fn load_runs_a_file_into_the_session() {
        let mut s = session();
        let path = std::env::temp_dir().join(format!(
            "titrate_repl_load_{}_{}.tr",
            std::process::id(),
            line!()
        ));
        std::fs::write(&path, "let loaded = 7;\nfn triple(v: int): int { return v * 3; }\n")
            .expect("write temp file");

        let command = format!(":load {}", path.display());
        eval(&mut s, &command);
        assert_eq!(eval(&mut s, "loaded + 1"), Some("8".to_string()));
        assert_eq!(eval(&mut s, "triple(loaded)"), Some("21".to_string()));

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn is_complete_ignores_braces_in_strings_and_comments() {
        assert!(is_complete("\"a { b\""));
        assert!(is_complete("// {"));
        assert!(is_complete("/* { */"));
        assert!(!is_complete("fn f() {"));
        assert!(!is_complete("/* open"));
        assert!(!is_complete("foo("));
    }
}
