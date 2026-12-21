//! Property test: a program the bytecode compiler accepts never panics in the VM.
//!
//! For each generated source that lexes and parses, the bytecode compiler may
//! reject it with a structured error. If it compiles, running it in the VM must
//! either finish or return a structured VM error -- never panic or hang. The VM
//! step cap bounds runaway loops and a worker-thread timeout bounds everything
//! else.
//!
//! Two generators feed the property: a structured one that builds type-plausible
//! `main` bodies (so the compile-then-run path is exercised often), and
//! token-level mutations of seed programs (so near-miss syntax reaches the
//! compiler). A fixed-seed LCG makes every failure reproducible.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use trc::ast::Declaration;
use trc::{bytecode, lexer, parser};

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

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        assert!(!items.is_empty(), "generator has an empty choice set");
        &items[self.range(0, items.len() - 1)]
    }
}

/// Valid programs used as mutation bases.
const SEEDS: &[&str] = &[
    r#"fn add(a: int, b: int): int { return a + b; }
fn main(): void {
    var a: int = 1;
    var i: int = 0;
    while (i < 3) { i = i + 1; a = add(a, i); }
    if (a > 2) { a = a - 1; } else { a = a + 1; }
}"#,
    r#"fn main(): void {
    var a: int = 10;
    var b: int = 3;
    var c: int = a / b + a % b;
    let t = (a, b);
    let (p, q) = t;
    a = p + q + c;
}"#,
    r#"class Point {
    public int x;
    public int y;
    public fn init(x: int, y: int) { this.x = x; this.y = y; }
    public fn sum(): int { return this.x + this.y; }
}
fn main(): void { let p = new Point(1, 2); let s = p.sum(); }"#,
    r#"fn main(): void {
    var s: string = "hello";
    var n: int = 0;
    for (i in 0..4) { n = n + i; }
    if (n > 0) { n = n * 2; }
}"#,
];

const POOL: &[&str] = &[
    "a", "b", "i", "x", "y", "p", "s", "n", "this", "fn", "class", "let", "var", "const", "public",
    "if", "else", "while", "for", "do", "return", "break", "continue", "new", "extends", "as",
    "is", "in", "true", "false", "null", "int", "string", "double", "bool", "void", "+", "-", "*",
    "/", "%", "==", "!=", "<", ">", "<=", ">=", "&&", "||", "!", "&", "|", "^", "<<", ">>", "=",
    "?", ":", "::", ".", ",", ";", "->", "=>", "..", "..=", "(", ")", "{", "}", "[", "]",
];

const MAX_TOKENS: usize = 200;
const ITERATIONS: usize = 400;
const STACK_SIZE: usize = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_STEPS: u64 = 200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// The source did not lex or parse.
    Skipped,
    /// The bytecode compiler rejected the program.
    NotCompiled,
    /// The VM rejected the program at run time.
    VmError,
    /// The VM ran the program to completion.
    Ran,
}

/// Generate a `main` body from type-plausible int and bool expressions.
fn int_expr(rng: &mut Lcg, depth: usize) -> String {
    if depth >= 3 {
        return format!("{}", rng.range(0, 50));
    }
    match rng.range(0, 8) {
        0..=2 => format!("{}", rng.range(0, 100)),
        3 => format!(
            "({} + {})",
            int_expr(rng, depth + 1),
            int_expr(rng, depth + 1)
        ),
        4 => format!(
            "({} - {})",
            int_expr(rng, depth + 1),
            int_expr(rng, depth + 1)
        ),
        5 => format!(
            "({} * {})",
            int_expr(rng, depth + 1),
            int_expr(rng, depth + 1)
        ),
        // Divisor may be zero on purpose: the VM must report it, not panic.
        6 => format!("({} / {})", int_expr(rng, depth + 1), rng.range(0, 4)),
        7 => format!("({} % {})", int_expr(rng, depth + 1), rng.range(0, 4)),
        _ => format!("(-{})", int_expr(rng, depth + 1)),
    }
}

fn bool_expr(rng: &mut Lcg, depth: usize) -> String {
    if depth >= 2 {
        return format!("({} < {})", int_expr(rng, 0), int_expr(rng, 0));
    }
    match rng.range(0, 5) {
        0 => format!("({} < {})", int_expr(rng, 1), int_expr(rng, 1)),
        1 => format!("({} == {})", int_expr(rng, 1), int_expr(rng, 1)),
        2 => format!("(!{})", bool_expr(rng, depth + 1)),
        3 => format!(
            "({} && {})",
            bool_expr(rng, depth + 1),
            bool_expr(rng, depth + 1)
        ),
        4 => format!(
            "({} || {})",
            bool_expr(rng, depth + 1),
            bool_expr(rng, depth + 1)
        ),
        _ => "true".to_string(),
    }
}

fn statement(rng: &mut Lcg) -> String {
    match rng.range(0, 6) {
        0 => format!("a = {};", int_expr(rng, 0)),
        1 => format!("b = {};", int_expr(rng, 0)),
        2 => format!(
            "if ({}) {{ a = {}; }} else {{ b = {}; }}",
            bool_expr(rng, 0),
            int_expr(rng, 0),
            int_expr(rng, 0)
        ),
        3 => format!(
            "while (i < {}) {{ i = i + 1; a = a + {}; }}",
            rng.range(0, 4),
            int_expr(rng, 0)
        ),
        4 => format!("a = helper({});", int_expr(rng, 0)),
        5 => format!("let c{} = {};", rng.range(0, 9), int_expr(rng, 0)),
        _ => "a = a + b;".to_string(),
    }
}

fn structured_program(rng: &mut Lcg) -> String {
    let mut body = String::from("fn helper(x: int): int { return x + 1; }\nfn main(): void {\n");
    body.push_str("    var a: int = 1;\n    var b: int = 2;\n    var i: int = 0;\n");
    for _ in 0..rng.range(3, 8) {
        body.push_str("    ");
        body.push_str(&statement(rng));
        body.push('\n');
    }
    body.push_str("}\n");
    body
}

fn mutated_program(rng: &mut Lcg) -> String {
    let seed = SEEDS[rng.range(0, SEEDS.len() - 1)];
    let mut tokens: Vec<String> = seed.split_whitespace().map(str::to_string).collect();

    for _ in 0..rng.range(1, 3) {
        if tokens.is_empty() {
            tokens.push(rng.pick(POOL).to_string());
            continue;
        }
        match rng.range(0, 3) {
            0 => {
                let at = rng.range(0, tokens.len());
                tokens.insert(at, rng.pick(POOL).to_string());
            }
            1 => {
                let at = rng.range(0, tokens.len() - 1);
                tokens.remove(at);
            }
            2 => {
                let at = rng.range(0, tokens.len() - 1);
                tokens[at] = rng.pick(POOL).to_string();
            }
            _ => {
                let a = rng.range(0, tokens.len() - 1);
                let b = rng.range(0, tokens.len() - 1);
                tokens.swap(a, b);
            }
        }
        if tokens.len() > MAX_TOKENS {
            tokens.truncate(MAX_TOKENS);
        }
    }

    tokens.join(" ")
}

fn generate(rng: &mut Lcg) -> String {
    if rng.range(0, 9) < 7 {
        structured_program(rng)
    } else {
        mutated_program(rng)
    }
}

fn exercise(source: &str) -> Stage {
    let tokens = match lexer::tokenize(source) {
        Ok(tokens) => tokens,
        Err(_) => return Stage::Skipped,
    };
    let program = match parser::parse(tokens) {
        Ok(program) => program,
        Err(_) => return Stage::Skipped,
    };
    // Mirror `bytecode::execute`: a program without an entry point is never run.
    let has_main = program
        .declarations
        .iter()
        .any(|d| matches!(d, Declaration::Function(f) if f.name == "main"));
    if !has_main {
        return Stage::Skipped;
    }

    let mut compiler = bytecode::Compiler::new();
    let compiled = match compiler.compile(&program) {
        Ok(compiled) => compiled,
        Err(_) => return Stage::NotCompiled,
    };

    let mut vm = bytecode::Vm::new();
    vm.set_max_steps(MAX_STEPS);
    vm.load_program(compiled);
    match vm.run() {
        Ok(()) => Stage::Ran,
        Err(_) => Stage::VmError,
    }
}

fn run_guarded(source: String) -> Result<Stage, String> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| exercise(&source)));
            let _ = tx.send(result);
        })
        .map_err(|_| "spawn-failed".to_string())?;

    match rx.recv_timeout(TIMEOUT) {
        Ok(Ok(stage)) => Ok(stage),
        Ok(Err(_)) => Err("panic".to_string()),
        Err(mpsc::RecvTimeoutError::Timeout) => Err("timeout".to_string()),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("panic".to_string()),
    }
}

#[test]
fn every_seed_parses() {
    for seed in SEEDS {
        let tokens = lexer::tokenize(seed).unwrap_or_else(|error| {
            panic!("seed failed to lex: {}\n--- seed ---\n{}", error, seed)
        });
        parser::parse(tokens).unwrap_or_else(|error| {
            panic!("seed failed to parse: {}\n--- seed ---\n{}", error, seed)
        });
    }
}

#[test]
fn compiled_programs_never_panic_in_the_vm() {
    let mut rng = Lcg::new(0x4259_5445_434F_4445);
    let mut compiled = 0usize;
    let mut ran = 0usize;
    let mut failures = 0usize;

    for iteration in 0..ITERATIONS {
        let source = generate(&mut rng);
        match run_guarded(source.clone()) {
            Ok(Stage::NotCompiled) | Ok(Stage::Skipped) => {}
            Ok(Stage::VmError) => compiled += 1,
            Ok(Stage::Ran) => {
                compiled += 1;
                ran += 1;
            }
            Err(error) => {
                failures += 1;
                if failures <= 5 {
                    eprintln!(
                        "{} on bytecode/VM property iteration {}:\n--- source ---\n{}",
                        error, iteration, source
                    );
                }
            }
        }
    }

    assert!(
        compiled > 0,
        "generator never produced a program the bytecode compiler accepted"
    );
    assert!(ran > 0, "no compiled program ran to completion in the VM");
    assert_eq!(
        failures, 0,
        "bytecode/VM property reported {} panics/timeouts out of {} iterations",
        failures, ITERATIONS
    );
}
