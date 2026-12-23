//! Regression tests: Long values must never be truncated when they flow
//! through 32-bit opcodes, and type inference must not demote a wide/unknown
//! operand to I32.
//!
//! Before the fix:
//!   - `long field + int`        -> wrapped at 32 bits
//!   - `int field * int field`   -> MUL_I64 wrapped at 32 bits
//!   - a plusDays loop           -> date jumped backwards past 2^31 ms

use trc::bytecode;
use trc::lexer;
use trc::parser;

fn run_source(source: &str) -> Result<Vec<String>, String> {
    let tokens = lexer::tokenize(source).map_err(|e| format!("tokenize: {}", e))?;
    let ast = parser::parse(tokens).map_err(|e| format!("parse: {}", e))?;
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler.compile(&ast)?;
    let mut vm = bytecode::Vm::new();
    vm.load_program(compiled);
    vm.run()?;
    Ok(vm.output)
}

fn run_ok(source: &str) -> String {
    run_source(source).expect("program should run").join("\n")
}

#[test]
fn long_plus_int() {
    let src = r#"
public class Box {
    public long v;
    public fn init(v: long) { this.v = v; }
}
public fn main(): void {
    let b: Box = new Box(5000000000L);
    io::println(Long.toString(b.v + 86400000));
}
"#;
    assert_eq!(run_ok(src), "5086400000");
}

#[test]
fn long_mul_int() {
    let src = r#"
public class Box {
    public long v;
    public fn init(v: long) { this.v = v; }
}
public fn main(): void {
    let b: Box = new Box(3000000000L);
    io::println(Long.toString(b.v * 2));
}
"#;
    assert_eq!(run_ok(src), "6000000000");
}

#[test]
fn long_arithmetic_through_class_field() {
    // Both operands are class fields (inferred Unknown at compile time) whose
    // runtime values are Int; the I64 opcode must still compute at 64 bits.
    let src = r#"
public class Num {
    public int a;
    public int b;
    public int c;
    public fn init(a: int, b: int, c: int) { this.a = a; this.b = b; this.c = c; }
    public fn product(): long { return this.a * this.b * this.c; }
}
public fn main(): void {
    let n: Num = new Num(10000, 10000, 100);
    io::println(Long.toString(n.product()));
}
"#;
    assert_eq!(run_ok(src), "10000000000");
}

#[test]
fn date_plus_days_loop() {
    // A plusDays loop that crosses 2^31 ms. A 32-bit truncation makes the
    // stored epoch jump backwards, which is what produced 1969 dates and
    // infinite loops in the calendar tests.
    let src = r#"
public class DayClock {
    public long epochMillis;
    public fn init() { this.epochMillis = 0L; }
    public fn plusDays(n: int): void {
        this.epochMillis = this.epochMillis + n * 86400000;
    }
}
public fn main(): void {
    let c: DayClock = new DayClock();
    var i: int = 0;
    while (i < 1000) {
        c.plusDays(1);
        i = i + 1;
    }
    io::println(Long.toString(c.epochMillis));
}
"#;
    assert_eq!(run_ok(src), "86400000000");
}
