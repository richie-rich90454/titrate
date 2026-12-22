//! WebAssembly backend conformance tests.
//!
//! Each test compiles a Titrate source through the real lexer/parser/analyzer,
//! lowers it to a `.wasm` module, executes that module on the `wasmi`
//! interpreter with the shared host runtime, and compares its captured output
//! byte-for-byte with the bytecode VM's output for the same source.

mod wasm_common;

use wasm_common::{assert_parity, assert_parity_with_root, assert_wasm_output, compile_wasm};

#[test]
fn wasm_emits_valid_magic() {
    let bytes = compile_wasm("public fn main(): void {}");
    assert_eq!(&bytes[..4], b"\0asm");
}

#[test]
fn wasm_dowhile_cfor_and_globals() {
    assert_parity(
        r#"
public fn main(): void {
    var i: int = 0;
    do {
        io::println("do " + Integer.toString(i));
        i = i + 1;
    } while (i < 3);
    for (let j = 0; j < 2; j++) {
        io::println("for " + Integer.toString(j));
    }
}
"#,
    );
}

#[test]
fn wasm_arithmetic_and_conversions() {
    assert_parity(
        r#"
public fn main(): void {
    io::println(Integer.toString(10 + 5));
    io::println(Integer.toString(20 - 8));
    io::println(Integer.toString(6 * 7));
    io::println(Integer.toString(100 / 3));
    io::println(Integer.toString(17 % 5));
    io::println(Double.toString(3.14159));
    io::println("The answer is " + Integer.toString(42));
    io::println(Double.toString(42 as double));
}
"#,
    );
}

#[test]
fn wasm_control_flow() {
    assert_parity(
        r#"
public fn main(): void {
    if (3 > 2) {
        io::println("greater");
    } else {
        io::println("not greater");
    }
    var i: int = 0;
    while (i < 3) {
        io::println(Integer.toString(i));
        i = i + 1;
    }
    var j: int = 0;
    while (true) {
        j = j + 1;
        if (j == 2) { continue; }
        if (j > 4) { break; }
        io::println("j=" + Integer.toString(j));
    }
    let label: string = 5 > 3 ? "yes" : "no";
    io::println(label);
}
"#,
    );
}

#[test]
fn wasm_functions_and_recursion() {
    assert_parity(
        r#"
fn add(a: int, b: int): int { return a + b; }
fn factorial(n: int): int {
    if (n <= 1) { return 1; }
    return n * factorial(n - 1);
}
public fn main(): void {
    io::println(Integer.toString(add(3, 4)));
    io::println(Integer.toString(factorial(6)));
}
"#,
    );
}

#[test]
fn wasm_operators_and_casts() {
    assert_parity(
        r#"
public fn main(): void {
    io::println(Integer.toString(5 & 3));
    io::println(Integer.toString(5 | 3));
    io::println(Integer.toString(5 ^ 3));
    io::println(Integer.toString(1 << 4));
    io::println(Integer.toString(16 >> 2));
    io::println(Boolean.toString(true && false));
    io::println(Boolean.toString(true || false));
    io::println(Boolean.toString(!true));
    io::println(Boolean.toString(5 > 3));
    io::println(Boolean.toString(3 >= 3));
    io::println(Boolean.toString(2 < 1));
    io::println(Boolean.toString(1 <= 1));
    io::println(Boolean.toString(5 == 5));
    io::println(Boolean.toString(4 != 5));
    io::println(Boolean.toString(-3 < 0));
}
"#,
    );
}

#[test]
fn wasm_strings_and_modules() {
    assert_parity(
        r#"
public fn main(): void {
    let s: string = "Hello, world";
    io::println(s);
    io::println(Integer.toString(String.length(s)));
    io::println(String.toUpperCase("abc"));
    io::println(String.toLowerCase("ABC"));
    io::println(String.substring("abcdef", 1, 4));
    io::println(Boolean.toString(String.startsWith("hello", "he")));
    io::println(Boolean.toString(String.endsWith("hello", "lo")));
    io::println(Integer.toString(Integer.parseInt("123")));
    io::println(Double.toString(Double.parseDouble("2.5")));
}
"#,
    );
}

#[test]
fn wasm_math() {
    assert_parity(
        r#"
public fn main(): void {
    io::println(Double.toString(MathAdvanced.sqrt(9.0)));
    io::println(Double.toString(MathAdvanced.pow(2.0, 10.0)));
    io::println(Double.toString(Math.abs(-3.5)));
    io::println(Double.toString(Math.floor(2.9)));
    io::println(Double.toString(Math.ceil(2.1)));
    io::println(Double.toString(Math.round(2.5)));
    // The analyzer desugars Math.sin into the VM's sin native; MathTrig.sin
    // is not a VM static call, so keep this spelling for cross-backend parity.
    io::println(Double.toString(Math.sin(0.0)));
}
"#,
    );
}

#[test]
fn wasm_math_extended() {
    assert_parity_with_root(
        r#"
import tt::math::Math;
public fn main(): void {
    io::println(Double.toString(Math.signum(-3.5)));
    io::println(Double.toString(Math.signum(0.0)));
    io::println(Double.toString(Math.signum(2.25)));
    io::println(Double.toString(Math.toRadians(180.0)));
    io::println(Double.toString(Math.toRadians(45.0)));
    io::println(Integer.toString(Math.gcd(12, 18)));
    io::println(Integer.toString(Math.gcd(-12, 18)));
    io::println(Integer.toString(Math.gcd(0, 0)));
    io::println(Integer.toString(Math.lcm(4, 6)));
    io::println(Integer.toString(Math.lcm(0, 5)));
    io::println(Integer.toString(Math.lcm(-4, 6)));
    io::println(Long.toString(Math.factorial(0)));
    io::println(Long.toString(Math.factorial(5)));
    io::println(Long.toString(Math.factorial(13)));
    io::println(Long.toString(Math.factorial(-2)));
}
"#,
        "../lib",
    );
}

#[test]
fn wasm_result_unwrap_or() {
    assert_parity(
        r#"
public fn def(): int { io::println("default"); return 0; }
public fn main(): void {
    let r: Result<int, string> = Ok(5);
    io::println(Integer.toString(r.unwrapOr(def())));
    let e: Result<int, string> = Err("bad");
    io::println(Integer.toString(e.unwrapOr(7)));
    io::println(Boolean.toString(r.isOk()));
    io::println(Boolean.toString(e.isErr()));
    io::println(Integer.toString(r.unwrap()));
    let s: Result<string, int> = Ok("hi");
    io::println(s.unwrapOr("none"));
    let se: Result<string, int> = Err(3);
    io::println(se.unwrapOr("none"));
}
"#,
    );
}

#[test]
fn wasm_classes() {
    assert_parity(
        r#"
class Circle {
    public double radius;
    public fn init(r: double) { this.radius = r; }
    public fn area(): double { return 3.14159 * this.radius * this.radius; }
    public fn describe(): void { io::println("Circle radius " + Double.toString(this.radius)); }
}
public fn main(): void {
    let c: Circle = new Circle(2.0);
    c.describe();
    io::println("Area: " + Double.toString(c.area()));
    c.radius = 3.0;
    io::println(Double.toString(c.radius));
}
"#,
    );
}

#[test]
fn wasm_switch_on_literals() {
    assert_parity(
        r#"
fn describe(n: int): string {
    switch (n) {
        case 0 => return "zero";
        case 1 => return "one";
        case _ => return "other";
    }
    return "other";
}
public fn main(): void {
    io::println(describe(0));
    io::println(describe(1));
    io::println(describe(9));
}
"#,
    );
}

#[test]
fn wasm_string_ordering_matches_llvm_bytes() {
    // The bytecode VM rejects ordering on strings; LLVM compares UTF-8 bytes
    // lexicographically, so WASM mirrors that behavior.
    assert_wasm_output(
        r#"
public fn main(): void {
    io::println(Boolean.toString("a" < "b"));
    io::println(Boolean.toString("b" <= "b"));
    io::println(Boolean.toString("abc" > "ab"));
    io::println(Boolean.toString("b" >= "c"));
    io::println(Boolean.toString("a" < "a"));
    io::println(Boolean.toString("a" != "b"));
}
"#,
        &["true", "true", "true", "false", "false", "true"],
    );
}

#[test]
fn wasm_null_literal_parity() {
    assert_parity(
        r#"
public fn main(): void {
    io::println(null);
    let x = null;
    io::println(x);
    io::println(Boolean.toString(null == null));
    io::println(Boolean.toString(null == ""));
    io::println(Boolean.toString(null != "x"));
}
"#,
    );
}

#[test]
fn wasm_string_substring_matches_vm() {
    // Character offsets with clamping at the end, exactly like the stdlib
    // String.substring the VM dispatches to.
    wasm_common::assert_parity(
        r#"
public fn main(): void {
    io::println(String.substring("aéb", 1, 3));
    io::println(String.substring("aéb", 0, 1));
    io::println(String.substring("aéb", 3, 4));
    io::println(String.substring("aéb", 1));
}
"#,
    );
}

#[test]
#[should_panic(expected = "String_substring: invalid range -1..2")]
fn wasm_string_substring_rejects_negative_range() {
    wasm_common::run_wasm(&compile_wasm(
        "public fn main(): void { io::println(String.substring(\"abc\", -1, 2)); }",
    ));
}

#[test]
fn wasm_math_constants_and_edge_helpers() {
    assert_parity(
        r#"
public fn main(): void {
    io::println(Double.toString(Math.inf()));
    io::println(Double.toString(Math.negInf()));
    io::println(Double.toString(Math.nan()));
    io::println(Double.toString(Math.maxDouble()));
    io::println(Double.toString(Math.minDouble()));
    io::println(Long.toString(Math.maxInt()));
    io::println(Long.toString(Math.minInt()));
    io::println(Long.toString(Math.absInt(-5)));
    io::println(Long.toString(Math.absInt(5)));
    io::println(Double.toString(Math.nextUp(1.0)));
    io::println(Double.toString(Math.nextDown(1.0)));
    io::println(Double.toString(Math.ulp(1.0)));
    io::println(Double.toString(Math.ulp(0.0)));
    io::println(Long.toString(Math.getExponent(8.0)));
    io::println(Long.toString(Math.getExponent(0.0)));
    io::println(Double.toString(Math.scalb(1.5, 2)));
    io::println(Double.toString(Math.fma(2.0, 3.0, 4.0)));
}
"#,
    );
}

#[test]
fn wasm_int_overflow_wraps_at_32_bits() {
    // `int` is 32-bit: add and multiply wrap modulo 2^32 like the VM.
    assert_parity(
        r#"
public fn main(): void {
    var a: int = 2147483647;
    io::println(Integer.toString(a + 1));
    var b: int = 2000000000;
    io::println(Integer.toString(b + b));
    var m: int = 100000;
    io::println(Integer.toString(m * m));
    var n: int = 65536;
    io::println(Integer.toString(n * n));
}
"#,
    );
}

#[test]
fn wasm_int_shift_masks_by_31() {
    // Shift counts are taken modulo the 32-bit width of `int`.
    assert_parity(
        r#"
public fn main(): void {
    var s: int = 1;
    io::println(Integer.toString(s << 32));
    io::println(Integer.toString(s << 33));
    io::println(Integer.toString(s << 40));
    var n: int = -8;
    io::println(Integer.toString(n >> 1));
    io::println(Integer.toString(n >> 32));
    io::println(Integer.toString(n >> 33));
    io::println(Integer.toString(n >>> 1));
    io::println(Integer.toString(n >>> 32));
}
"#,
    );
}

#[test]
fn wasm_int_comparison_uses_32_bit_signed_view() {
    // After wrapping, INT_MAX + 1 is negative and compares below zero.
    assert_parity(
        r#"
public fn main(): void {
    var c: int = 2147483647;
    c = c + 1;
    io::println(Boolean.toString(c < 0));
    io::println(Boolean.toString(c > 0));
    io::println(Boolean.toString(c <= -1));
    var d: int = -2147483647;
    d = d - 1;
    io::println(Boolean.toString(d < 0));
    io::println(Boolean.toString(d == d));
}
"#,
    );
}

#[test]
fn wasm_long_is_unaffected_by_32_bit_wrapping() {
    // `long` stays 64-bit for arithmetic and shifts, and `int + long`
    // promotes to `long`.
    assert_parity(
        r#"
public fn main(): void {
    var l: long = 2147483647L;
    l = l + 1;
    io::println(Long.toString(l));
    var m: long = 100000L;
    io::println(Long.toString(m * m));
    var s: long = 1L;
    io::println(Long.toString(s << 32));
    io::println(Long.toString(s << 40));
    var n: long = -8L;
    io::println(Long.toString(n >> 1));
    io::println(Long.toString(n >>> 1));
    var i: int = 2147483647;
    io::println(Long.toString(i + l));
}
"#,
    );
}

#[test]
fn wasm_int_division_wraps_min_by_negative_one() {
    // INT_MIN / -1 wraps to INT_MIN and INT_MIN % -1 is 0, as in the VM;
    // ordinary division keeps truncation toward zero.
    assert_parity(
        r#"
public fn main(): void {
    var min: int = 1 << 31;
    var neg: int = -1;
    io::println(Integer.toString(min / neg));
    io::println(Integer.toString(min % neg));
    io::println(Integer.toString(17 / 5));
    io::println(Integer.toString(17 % 5));
    io::println(Integer.toString(-17 / 5));
    io::println(Integer.toString(-17 % 5));
    var lmin: long = 1L << 63;
    var lneg: long = -1L;
    io::println(Long.toString(lmin / lneg));
    io::println(Long.toString(lmin % lneg));
    io::println(Long.toString(10000000000L / 3L));
    io::println(Long.toString(10000000000L % 3L));
}
"#,
    );
}

#[test]
fn wasm_primitive_conversions() {
    assert_parity(
        r#"
public fn main(): void {
    let i: int = 5;
    io::println(Double.toString(i.toDouble()));
    io::println(Long.toString(i.toLong()));
    io::println(i.toString());
    let d: double = 2.7;
    io::println(Integer.toString(d.toInt()));
    let nd: double = -2.7;
    io::println(Integer.toString(nd.toInt()));
    let c: int = 65;
    io::println(c.toChar().toString());
    io::println(9731.toChar().toString());
}
"#,
    );
}

