//! Deterministic fuzz harness for the semantic analyzer.
//!
//! Each iteration mutates one of a few valid seed snippets at the token level,
//! then runs lexer -> parser -> analyzer inside a worker thread with a timeout.
//! A source that fails to lex or parse is skipped; anything that reaches the
//! analyzer must finish with a structured `Ok`/`Err`, never a panic or a hang.
//!
//! The generator is a fixed-seed linear congruential generator, so a failure is
//! reproducible from the iteration number alone. Standard library only.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use trc::{analyzer, lexer, parser};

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

/// Valid snippets covering analyzer paths: ownership moves, borrows, `?`,
/// classes, interfaces, enums, generics, closures, casts, `is`, patterns.
const SEEDS: &[&str] = &[
    r#"fn take(o: string): void { let m = o; io::println(m); }
fn may(): Result<int, string> { return Ok(1); }
fn use_it(): int { let r = may()?; return r; }
fn main(): void { let s = "hi"; take(s); take(s); }"#,
    r#"interface Shape { fn area(): double; fn name(): string { return "shape"; } }
class Circle implements Shape {
    public double radius;
    public fn init(r: double) { this.radius = r; }
    public fn area(): double { return 3.14 * this.radius * this.radius; }
    public fn name(): string { return "circle"; }
}
enum Color { Red, Green, Blue }
fn main(): void { let c = new Circle(2.0); io::println(c.area()); }"#,
    r#"fn classify(x: int): string {
    switch (x) { case 0 => return "zero"; case _ => return "other"; }
}
fn main(): void {
    var i: int = 0;
    while (i < 3) { i++; }
    for (n in 0..=3) { io::println(n); }
    do { i--; } while (i > 0);
    let t = (1, "a");
    let (a, b) = t;
    let label = a > 0 ? "pos" : "neg";
    io::println(classify(a) + label + b);
}"#,
    r#"class Box<T> { public T value; public fn init(v: T) { this.value = v; } }
fn map<T, R>(list: ArrayList<T>, f: fn(T): R): ArrayList<R> {
    let out = new ArrayList<R>();
    for (item in list) { out.add(f(item)); }
    return out;
}
class Animal { public fn speak(): string { return "..."; } }
class Dog extends Animal { public fn speak(): string { return "woof"; } }
fn main(): void {
    let b = new Box<int>(5);
    let sq = fn(x: int): int => x * x;
    let xs = new ArrayList<int>();
    xs.add(1);
    let ys = map(xs, sq);
    let d = b.value as double;
    let dog = new Dog();
    if (dog is Animal) { io::println(d); }
}"#,
    r#"fn borrow(x: &int): int { return *x; }
fn main(): void {
    let n = 3;
    let r = &n;
    let v = borrow(r);
    let o: Optional<int> = Optional.of(v);
    if (o.isPresent()) { io::println(o.get()); }
}"#,
    r#"fn main(): void {
    let m = HashMap<string, int>();
    m.put("a", 1);
    unsafe { let x = 1; }
    region scratch { let y = 2; }
    while (m.size() > 0) { m.remove("a"); }
}"#,
];

/// Tokens spliced into seeds to explore near-miss syntax the analyzer may see.
const POOL: &[&str] = &[
    "x", "y", "i", "count", "foo", "T", "self", "fn", "class", "interface", "enum", "let", "var",
    "const", "public", "private", "if", "else", "while", "for", "do", "switch", "case", "default",
    "return", "break", "continue", "new", "this", "super", "extends", "implements", "as", "is",
    "in", "with", "where", "region", "unsafe", "async", "await", "true", "false", "null", "int",
    "string", "double", "bool", "void", "Result", "Ok", "Err", "Optional", "+", "-", "*", "/", "%",
    "==", "!=", "<", ">", "<=", ">=", "&&", "||", "!", "&", "|", "^", "~", "<<", ">>", "=", "+=", "?",
    ":", "::", ".", ",", ";", "->", "=>", "..", "..=", "|>", "(", ")", "{", "}", "[", "]",
];

const MAX_TOKENS: usize = 200;
const ITERATIONS: usize = 250;
const STACK_SIZE: usize = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// The source did not lex or parse; the analyzer is never reached.
    Skipped,
    /// The analyzer returned `Ok` or `Err` without panicking.
    Analyzed,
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
    let _ = analyzer::analyze(&program);
    Outcome::Analyzed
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
fn analyzer_fuzz_never_panics_or_hangs() {
    let mut rng = Lcg::new(0x414E_414C_595A_4552);
    let mut analyzed = 0usize;
    let mut failures = 0usize;

    for iteration in 0..ITERATIONS {
        let source = generate(&mut rng);
        match run_guarded(source.clone()) {
            Ok(Outcome::Analyzed) => analyzed += 1,
            Ok(Outcome::Skipped) => {}
            Err(kind) => {
                failures += 1;
                if failures <= 5 {
                    eprintln!(
                        "{} on analyzer fuzz iteration {}:\n--- source ---\n{}",
                        kind, iteration, source
                    );
                }
            }
        }
    }

    assert!(analyzed > 0, "generator never produced a program the analyzer ran on");
    assert_eq!(
        failures, 0,
        "analyzer fuzz reported {} panics/timeouts out of {} iterations",
        failures, ITERATIONS
    );
}
