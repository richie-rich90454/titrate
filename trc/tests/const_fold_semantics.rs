// Regression tests: folded and unfolded int expressions must agree.
// Int literals are 32-bit (`int`), so shifts mask at 32 bits, arithmetic
// wraps at 32 bits, and `L`-suffixed/long operands keep 64-bit semantics.
use trc::lexer;
use trc::parser;
use trc::bytecode;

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

fn assert_output(output: &[String], expected: &str) {
    let actual: String = output.join("\n");
    assert_eq!(actual, expected.trim_end().replace("\r\n", "\n"));
}

#[test]
fn int_shift_counts_mask_at_32_bits() {
    let src = r#"
public fn main(): void {
    io::println(Integer.toString(1 << 32));
    io::println(Integer.toString(1 << 31));
    io::println(Integer.toString(16 >> 32));
    io::println(Integer.toString(-1 >>> 1));
}
"#;
    let output = run_source(src).expect("should run");
    assert_output(&output, "1\n-2147483648\n16\n2147483647");
}

#[test]
fn int_arithmetic_wraps_at_32_bits() {
    let src = r#"
public fn main(): void {
    io::println(Integer.toString(2147483647 + 1));
    io::println(Integer.toString(-2147483647 - 1));
    io::println(Integer.toString(65536 * 65536));
    io::println(Integer.toString(-2147483647 - 1 == -2147483648));
}
"#;
    let output = run_source(src).expect("should run");
    assert_output(&output, "-2147483648\n-2147483648\n0\ntrue");
}

#[test]
fn folded_and_unfolded_int_expressions_agree() {
    let src = r#"
public fn main(): void {
    var x: int = 1;
    var maxI: int = 2147483647;
    var minI: int = maxI + 1;
    io::println(Boolean.toString((1 << 32) == (x << 32)));
    io::println(Boolean.toString((maxI + 1) == (2147483647 + 1)));
    io::println(Boolean.toString(minI == (2147483647 + 1)));
}
"#;
    let output = run_source(src).expect("should run");
    assert_output(&output, "true\ntrue\ntrue");
}

#[test]
fn mixed_int_long_comparisons_use_value() {
    let src = r#"
public fn main(): void {
    var i: int = -1;
    var l: long = 4294967295L;
    io::println(Boolean.toString(i < l));
    io::println(Boolean.toString(i == -1L));
    io::println(Boolean.toString((2147483647 + 1) == -2147483648L));
}
"#;
    let output = run_source(src).expect("should run");
    assert_output(&output, "true\ntrue\ntrue");
}

#[test]
fn long_literals_keep_64_bit_semantics() {
    let src = r#"
public fn main(): void {
    io::println((1L << 32).toString());
    io::println((1L << 31).toString());
    io::println((2147483647L + 1L).toString());
}
"#;
    let output = run_source(src).expect("should run");
    assert_output(&output, "4294967296\n2147483648\n2147483648");
}
