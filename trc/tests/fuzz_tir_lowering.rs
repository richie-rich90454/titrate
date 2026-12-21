//! Deterministic fuzz harness for TIR lowering.
//!
//! Each iteration mutates one of a few conformance-like seed programs at the
//! token level, then runs lexer -> parser -> `tir::lower` inside a worker thread
//! with a timeout. Lowering is allowed to succeed or to reject a construct with
//! a structured error; a panic or a hang is a failure.
//!
//! The generator is a fixed-seed linear congruential generator, so a failure is
//! reproducible from the iteration number alone. Standard library only.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use trc::{lexer, parser, tir};

/// 64-bit linear congruential generator (Numerical Recipes constants).
struct Lcg {
    state: u64,
}

impl Lcg {
    fn new(seed: u64) -> Self {
        Lcg {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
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
        assert!(!items.is_empty(), "fuzz generator has an empty choice set");
        &items[self.range(0, items.len() - 1)]
    }
}

/// Seeds mix constructs TIR lowers (loops, classes, inheritance, `with`,
/// `while let`, tuple destructuring) with constructs it rejects (`switch`,
/// `enum`, `interface`, `try`, closures, `?`), so both the `Ok` and `Err` paths
/// are exercised.
const SEEDS: &[&str] = &[
    r#"fn add(a: int, b: int): int { return a + b; }
fn main(): void {
    let x = add(1, 2);
    var i: int = 0;
    while (i < x) { i = i + 1; if (i == 2) { continue; } }
    for (n in 0..x) { io::println(n); }
    do { i = i - 1; } while (i > 0);
    let t = (1, "a");
    let (a, b) = t;
    let s = x > 0 ? "pos" : "neg";
    unsafe { let u = 1; }
    region r { let v = 2; }
}"#,
    r#"class Point {
    public double x;
    public double y;
    public fn init(x: double, y: double) { this.x = x; this.y = y; }
    public fn sum(): double { return this.x + this.y; }
}
class Point3 extends Point {
    public double z;
    public fn init(x: double, y: double, z: double) { super.init(x, y); this.z = z; }
    public fn total(): double { return super.sum() + this.z; }
}
fn main(): void { let p = new Point3(1.0, 2.0, 3.0); io::println(p.total()); }"#,
    r#"fn main(): void {
    let r = Result<int, string>::ok(1);
    while let v = r { io::println(v); }
    with (r) { io::println(1); }
}"#,
    r#"enum Color { Red, Green }
interface Shape { fn area(): int; }
fn main(): void {
    switch (1) { case 0 => io::println(0); case _ => io::println(1); }
    try { throw "x"; } catch (e: string) { io::println(e); }
    let c = fn(x: int): int => x;
}"#,
];

/// Tokens spliced into seeds to explore near-miss syntax at lowering time.
const POOL: &[&str] = &[
    "x", "y", "i", "n", "p", "this", "super", "fn", "class", "interface", "enum", "let", "var",
    "const", "public", "private", "if", "else", "while", "for", "do", "switch", "case", "default",
    "return", "break", "continue", "new", "extends", "implements", "as", "is", "in", "with",
    "region", "unsafe", "true", "false", "null", "int", "string", "double", "bool", "void",
    "Result", "Ok", "Err", "+", "-", "*", "/", "%", "==", "!=", "<", ">", "<=", ">=", "&&", "||",
    "!", "&", "|", "^", "<<", ">>", "=", "?", ":", "::", ".", ",", ";", "->", "=>", "..", "..=", "(",
    ")", "{", "}", "[", "]",
];

const MAX_TOKENS: usize = 220;
const ITERATIONS: usize = 250;
const STACK_SIZE: usize = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// The source did not lex or parse; lowering is never reached.
    Skipped,
    /// Lowering returned `Ok` or `Err` without panicking.
    Lowered,
}

fn exercise(source: &str) -> Outcome {
    let tokens = match lexer::tokenize(source) {
        Ok(tokens) => tokens,
        Err(_) => return Outcome::Skipped,
    };
    let program = match parser::parse(tokens) {
        Ok(program) => program,
        Err(_) => return Outcome::Skipped,
    };
    let _ = tir::lower(&program);
    Outcome::Lowered
}

fn run_guarded(source: String) -> Result<Outcome, &'static str> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| exercise(&source)));
            let _ = tx.send(result);
        })
        .map_err(|_| "spawn-failed")?;

    match rx.recv_timeout(TIMEOUT) {
        Ok(Ok(outcome)) => Ok(outcome),
        Ok(Err(_)) => Err("panic"),
        Err(mpsc::RecvTimeoutError::Timeout) => Err("timeout"),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("panic"),
    }
}

fn generate(rng: &mut Lcg) -> String {
    let seed = SEEDS[rng.range(0, SEEDS.len() - 1)];
    let mut tokens: Vec<String> = seed.split_whitespace().map(str::to_string).collect();

    for _ in 0..rng.range(1, 4) {
        if tokens.is_empty() {
            tokens.push(rng.pick(POOL).to_string());
            continue;
        }
        match rng.range(0, 4) {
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
            3 => {
                let a = rng.range(0, tokens.len() - 1);
                let b = rng.range(0, tokens.len() - 1);
                tokens.swap(a, b);
            }
            _ => {
                let at = rng.range(0, tokens.len() - 1);
                let dup = tokens[at].clone();
                tokens.insert(at, dup);
            }
        }
        if tokens.len() > MAX_TOKENS {
            tokens.truncate(MAX_TOKENS);
        }
    }

    tokens.join(" ")
}

#[test]
fn every_seed_parses() {
    for seed in SEEDS {
        let tokens = lexer::tokenize(seed)
            .unwrap_or_else(|error| panic!("seed failed to lex: {}\n--- seed ---\n{}", error, seed));
        parser::parse(tokens)
            .unwrap_or_else(|error| panic!("seed failed to parse: {}\n--- seed ---\n{}", error, seed));
    }
}

#[test]
fn tir_lowering_fuzz_never_panics_or_hangs() {
    let mut rng = Lcg::new(0x5449_524C_4F57_4552);
    let mut lowered = 0usize;
    let mut failures = 0usize;

    for iteration in 0..ITERATIONS {
        let source = generate(&mut rng);
        match run_guarded(source.clone()) {
            Ok(Outcome::Lowered) => lowered += 1,
            Ok(Outcome::Skipped) => {}
            Err(kind) => {
                failures += 1;
                if failures <= 5 {
                    eprintln!(
                        "{} on TIR lowering fuzz iteration {}:\n--- source ---\n{}",
                        kind, iteration, source
                    );
                }
            }
        }
    }

    assert!(lowered > 0, "generator never produced a program TIR lowering ran on");
    assert_eq!(
        failures, 0,
        "TIR lowering fuzz reported {} panics/timeouts out of {} iterations",
        failures, ITERATIONS
    );
}
