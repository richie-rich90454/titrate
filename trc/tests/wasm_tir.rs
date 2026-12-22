//! VM-parity tests for the TIR-driven WASM path.
//!
//! Each case compiles the source through the ordinary front end, lowers it to
//! TIR, emits WASM from TIR (`compile_tir_extended_to_wasm` or
//! `compile_tir_to_wasm`), runs that module on `wasmi`, and compares its output
//! byte-for-byte with the bytecode VM.
//!
//! The programs mirror the AST-path conformance cases in `wasm_conformance.rs`
//! for the constructs the TIR path supports: straight-line code, locals,
//! arithmetic, `if`/`else`, `return`, direct calls, `while` loops, literal
//! `switch`, string indexing and `try`/`catch`.

mod wasm_common;

use wasm_common::{run_vm, run_wasm, typed_ast};

/// Compile source through TIR using the extended path (the fuller TIR entry
/// point: it also expands `for-in` over typed collections).
fn compile_tir(src: &str) -> Vec<u8> {
    let typed = typed_ast(src);
    let tir = trc::tir::lower(&typed).expect("lower to TIR");
    trc::codegen::wasm::compile_tir_extended_to_wasm(&tir).expect("TIR to WASM")
}

/// Compile source through the base TIR path (no extension rewrites).
fn compile_tir_base(src: &str) -> Vec<u8> {
    let typed = typed_ast(src);
    let tir = trc::tir::lower(&typed).expect("lower to TIR");
    trc::codegen::wasm::compile_tir_to_wasm(&tir).expect("TIR to WASM")
}

fn assert_parity_with(bytes: &[u8], src: &str) {
    let wasm = run_wasm(bytes);
    let vm = run_vm(src);
    assert_eq!(wasm, vm, "TIR WASM output diverged from bytecode VM");
}

/// Assert the TIR->WASM output matches the bytecode VM exactly.
fn assert_tir_parity(src: &str) {
    assert_parity_with(&compile_tir(src), src);
}

#[test]
fn tir_straight_line_locals_and_arithmetic() {
    assert_tir_parity(
        r#"
public fn main(): void {
    let a: int = 10;
    let b: int = 3;
    io::println(a + b);
    io::println(a - b);
    io::println(a * b);
    io::println(a / b);
    io::println(a % b);
    io::println(-7 / 2);
    io::println(-7 % 2);
    let d: double = 2.5;
    io::println(d * 2.0);
    io::println(5.0 % 2.0);
    io::println(-a);
    io::println((a + b) * (a - b));
}
"#,
    );
}

#[test]
fn tir_matches_conformance_arithmetic_and_conversions() {
    // Same program as `wasm_arithmetic_and_conversions` in wasm_conformance.rs.
    assert_tir_parity(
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
fn tir_if_else() {
    assert_tir_parity(
        r#"
public fn main(): void {
    let n: int = 4;
    if (n > 3) {
        io::println("big");
    } else {
        io::println("small");
    }
    if (n % 2 == 0) {
        io::println("even");
    }
    let label: string = n > 3 ? "yes" : "no";
    io::println(label);
}
"#,
    );
}

#[test]
fn tir_matches_conformance_control_flow() {
    // Same program as `wasm_control_flow` in wasm_conformance.rs.
    assert_tir_parity(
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
fn tir_return_and_direct_calls() {
    assert_tir_parity(
        r#"
fn add(a: int, b: int): int {
    return a + b;
}
fn sign(n: int): int {
    if (n < 0) { return -1; }
    if (n > 0) { return 1; }
    return 0;
}
fn describe(n: int): string {
    if (n >= 90) { return "A"; } else if (n >= 80) { return "B"; }
    if (n >= 70) { return "C"; }
    return "F";
}
public fn main(): void {
    io::println(add(3, 4));
    io::println(sign(-9));
    io::println(sign(0));
    io::println(sign(2));
    io::println(describe(95));
    io::println(describe(85));
    io::println(describe(75));
    io::println(describe(10));
}
"#,
    );
}

#[test]
fn tir_matches_conformance_functions_and_recursion() {
    // Same program as `wasm_functions_and_recursion` in wasm_conformance.rs.
    assert_tir_parity(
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
fn tir_while_loop_break_continue() {
    assert_tir_parity(
        r#"
public fn main(): void {
    var i: int = 0;
    while (i < 5) {
        i = i + 1;
        if (i == 2) { continue; }
        if (i == 4) { break; }
        io::println(i);
    }
    io::println(i);
    var nested: int = 0;
    while (nested < 3) {
        var inner: int = 0;
        while (inner < 2) {
            io::println(nested * 10 + inner);
            inner = inner + 1;
        }
        nested = nested + 1;
    }
}
"#,
    );
}

#[test]
fn tir_operators_and_casts() {
    // Same operator set as `wasm_operators_and_casts` in wasm_conformance.rs.
    assert_tir_parity(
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
    io::println(3 as double + 0.5);
    io::println(2.9 as int);
}
"#,
    );
}

#[test]
fn tir_int_overflow_wraps_at_32_bits() {
    // `int` is 32-bit on the TIR path too: add and multiply wrap modulo 2^32.
    assert_tir_parity(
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
fn tir_int_shift_masks_by_31() {
    // Shift counts are taken modulo the 32-bit width of `int`.
    assert_tir_parity(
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
fn tir_int_comparison_uses_32_bit_signed_view() {
    // After wrapping, INT_MAX + 1 is negative and compares below zero.
    assert_tir_parity(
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
fn tir_long_is_unaffected_by_32_bit_wrapping() {
    // `long` stays 64-bit for arithmetic and shifts, and `int + long`
    // promotes to `long`.
    assert_tir_parity(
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
fn tir_numeric_intrinsics_use_32_bit_width() {
    // The bytecode VM has no native for these `Integer` bit methods, so the
    // WASM output is asserted directly. The 32-bit forms are required:
    // clz(0)=32, clz(1)=31, popcnt(-1)=32, ctz(8)=3, and rotl by 32 is a no-op.
    let bytes = compile_tir(
        r#"
public fn main(): void {
    io::println(Integer.toString(Integer.numberOfLeadingZeros(0)));
    io::println(Integer.toString(Integer.numberOfLeadingZeros(1)));
    io::println(Integer.toString(Integer.bitCount(-1)));
    io::println(Integer.toString(Integer.numberOfTrailingZeros(8)));
    io::println(Integer.toString(Integer.rotateLeft(1, 32)));
}
"#,
    );
    assert_eq!(run_wasm(&bytes), vec!["32", "31", "32", "3", "1"]);
}

#[test]
fn tir_do_while_is_desugared() {
    assert_tir_parity(
        r#"
public fn main(): void {
    var i: int = 0;
    do {
        io::println(i);
        i = i + 1;
    } while (i < 3);
}
"#,
    );
}

#[test]
fn tir_ext_expands_for_in_over_typed_list() {
    assert_tir_parity(
        r#"
public fn main(): void {
    let xs: ArrayList<int> = new ArrayList<int>();
    for (x in xs) {
        io::println(x);
    }
}
"#,
    );
}

#[test]
fn base_tir_path_matches_vm() {
    let src = r#"
fn fib(n: int): int {
    if (n < 2) { return n; }
    return fib(n - 1) + fib(n - 2);
}
public fn main(): void {
    var i: int = 0;
    while (i < 8) {
        io::println(fib(i));
        i = i + 1;
    }
}
"#;
    assert_parity_with(&compile_tir_base(src), src);
}

#[test]
fn tir_global_reads_and_writes_run() {
    // The single-program VM does not register top-level `var` globals, so
    // there is no VM parity to compare against; assert the WASM output.
    let src = r#"
var g: int = 5;
public fn main(): void {
    io::println(g);
    g = g + 1;
    io::println(g);
}
"#;
    assert_eq!(run_wasm(&compile_tir(src)), vec!["5", "6"]);
}

#[test]
fn tir_switch_literal_cases_and_default() {
    assert_tir_parity(
        r#"
public fn main(): void {
    let n: int = 2;
    switch (n) {
        case 0 => io::println("zero");
        case 1 => io::println("one");
        case _ => io::println("other");
    }
    switch (n) {
        case 2 => io::println("two");
    }
    switch (n) {
        case 9 => io::println("nine");
    }
    let s: string = "b";
    switch (s) {
        case "a" => io::println("A");
        case "b" => io::println("B");
        case _ => io::println("?");
    }
}
"#,
    );
}

#[test]
fn tir_string_indexing() {
    assert_tir_parity(
        r#"
public fn main(): void {
    let s: string = "hello";
    io::println(s[0]);
    io::println(s[4]);
    var i: int = 1;
    io::println(s[i]);
}
"#,
    );
}

#[test]
fn tir_try_catch_handles_throw() {
    assert_tir_parity(
        r#"
public fn main(): void {
    try {
        io::println("before");
        throw "boom";
        io::println("unreachable");
    } catch (e: string) {
        io::println("caught " + e);
    }
    io::println("after");
    try {
        io::println("clean");
    } catch (e: string) {
        io::println("never");
    }
}
"#,
    );
}

#[test]
fn tir_rejects_unmodeled_constructs_explicitly() {
    // C-style `for` is not modeled by TIR, and `throw` outside a `try` has no
    // handler to break out of; the lowering must say so instead of silently
    // dropping them.
    for (src, needle) in [
        (
            "public fn main(): void { for (let i = 0; i < 2; i++) { io::println(i); } }",
            "C-style for",
        ),
        ("public fn main(): void { throw \"boom\"; }", "throw"),
    ] {
        let typed = typed_ast(src);
        let error = trc::tir::lower(&typed).expect_err("TIR must reject the construct");
        assert!(error.contains(needle), "expected '{}', got '{}'", needle, error);
    }
}
