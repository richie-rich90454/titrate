//! Integration tests for the `--jit` execution path.
//!
//! These run the real `trc` binary twice: once with the bytecode VM and once
//! with `--jit`, and require identical program output. The JIT path is allowed
//! to fall back to the VM only with an explicit diagnostic on stderr.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn write_program(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("trc_jit_exec_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join(name);
    fs::write(&path, source).expect("write program");
    path
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_trc"))
        .args(args)
        .output()
        .expect("run trc")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

/// Whether this test build can actually compile native code.
fn jit_backend_available() -> bool {
    cfg!(feature = "jit")
        && cfg!(any(target_arch = "x86_64", target_arch = "x86"))
        && !cfg!(target_arch = "wasm32")
}

/// Run `source` through the VM and through `--jit` and require the same
/// stdout. A supported program must not fall back when the backend is present.
fn assert_jit_matches_vm(name: &str, source: &str, supported: bool) {
    let path = write_program(name, source);
    let path = path.to_str().expect("utf-8 path");

    let vm = run(&[path]);
    let jit = run(&["--jit", path]);

    assert!(vm.status.success(), "vm failed: {}", stderr(&vm));
    assert!(jit.status.success(), "jit run failed: {}", stderr(&jit));
    assert!(!stdout(&vm).is_empty(), "the test program should print something");
    assert_eq!(stdout(&jit), stdout(&vm), "jit output differs from the vm for {}", name);

    if supported && jit_backend_available() {
        assert!(
            !stderr(&jit).contains("falling back"),
            "supported program should run natively, not fall back: {}",
            stderr(&jit)
        );
    }
    if !supported {
        assert!(
            stderr(&jit).contains("falling back to the VM"),
            "fallback must be explicit, got stderr: {}",
            stderr(&jit)
        );
    }
}

const SUPPORTED: &str = r#"
public fn main(): void {
    io::println("hello from jit");
    let x = 2 + 3 * 4;
    io::println(x);
    var i: int = 0;
    while (i < 3) {
        io::println(i);
        i = i + 1;
    }
}
"#;

const FUNCTIONS_AND_RECURSION: &str = r#"
public fn fib(n: int): int {
    if (n < 2) { return n; }
    return fib(n - 1) + fib(n - 2);
}

public fn greet(name: string, times: int): string {
    var out: string = "";
    var i: int = 0;
    while (i < times) {
        out = out + name;
        i = i + 1;
    }
    return out;
}

public fn main(): void {
    io::println(fib(10));
    io::println(greet("ab", 3));
}
"#;

const DOUBLES: &str = r#"
public fn scale(x: double, factor: double): double {
    return x * factor;
}

public fn main(): void {
    let x = 1.5;
    let y = 2.25;
    io::println(x + y);
    io::println(scale(x, 4.0));
    io::println(x < y);
    io::println(x / 2.0);
}
"#;

const FOR_RANGES: &str = r#"
public fn main(): void {
    var total: int = 0;
    for (i in 0..5) {
        total = total + i;
    }
    io::println(total);
    for (j in 1..=3) {
        io::println(j);
    }
}
"#;

const STRINGS: &str = r#"
public fn main(): void {
    let a = "hello";
    let b = "world";
    io::println(a + ", " + b);
    io::println(a == "hello");
    io::println(a != b);
}
"#;

const UNSUPPORTED: &str = r#"
public fn main(): void {
    var i: int = 0;
    do {
        io::println(i);
        i = i + 1;
    } while (i < 3);
}
"#;

const TIERING: &str = r#"
public fn fib(n: int): int {
    if (n < 2) { return n; }
    return fib(n - 1) + fib(n - 2);
}

public fn loopSum(n: int): int {
    var total: int = 0;
    var i: int = 0;
    while (i < n) {
        total = total + i;
        i = i + 1;
    }
    return total;
}

public fn main(): void {
    var total: int = 0;
    var k: int = 0;
    while (k < 200) {
        total = total + fib(10);
        k = k + 1;
    }
    io::println(total);
    io::println(loopSum(60000));
    io::println(loopSum(60000));
}
"#;

const INT_OVERFLOW: &str = r#"
public fn loopSum(n: int): int {
    var total: int = 0;
    var i: int = 0;
    while (i < n) {
        total = total + i;
        i = i + 1;
    }
    return total;
}

public fn main(): void {
    io::println(loopSum(200000));
    io::println(2147483647 + 1);
    io::println(100000 * 100000);
}
"#;

const INT_WRAP_COMPARISONS: &str = r#"
public fn main(): void {
    var x: int = 2147483647;
    io::println(x + 1);
    io::println((x + 1) < 0);
    io::println((x + 1) > x);
    var y: int = -2147483647;
    io::println(y - 2);
    io::println(y < 0);
    io::println(1 << 33);
    io::println(-1 >> 1);
}
"#;

const LONG_STAYS_64_BIT: &str = r#"
public fn main(): void {
    var big: long = 3000000000;
    io::println(big + big);
    io::println(big * big);
    io::println(big > 2147483647);
}
"#;

#[test]
fn jit_produces_the_same_output_as_the_vm() {
    assert_jit_matches_vm("supported.tr", SUPPORTED, true);
}

#[test]
fn jit_runs_user_function_calls_and_recursion() {
    assert_jit_matches_vm("functions.tr", FUNCTIONS_AND_RECURSION, true);
}

#[test]
fn jit_runs_double_arithmetic() {
    assert_jit_matches_vm("doubles.tr", DOUBLES, true);
}

#[test]
fn jit_runs_for_loops_over_ranges() {
    assert_jit_matches_vm("for_ranges.tr", FOR_RANGES, true);
}

#[test]
fn jit_runs_string_equality_and_concatenation() {
    assert_jit_matches_vm("strings.tr", STRINGS, true);
}

#[test]
fn int_arithmetic_wraps_at_32_bits_like_the_vm() {
    assert_jit_matches_vm("int_overflow.tr", INT_OVERFLOW, true);
}

#[test]
fn int_comparisons_across_the_wrap_boundary_match_the_vm() {
    assert_jit_matches_vm("int_wrap_compare.tr", INT_WRAP_COMPARISONS, true);
}

#[test]
fn long_arithmetic_stays_64_bit() {
    assert_jit_matches_vm("long_64.tr", LONG_STAYS_64_BIT, true);
}

#[test]
fn unsupported_constructs_fall_back_explicitly() {
    assert_jit_matches_vm("unsupported.tr", UNSUPPORTED, false);
}

/// A recursive function tiers up from its call count and a loop-heavy
/// function from its back edges; both must be compiled in the background and
/// still produce the VM's exact output.
#[test]
fn hot_functions_are_tiered_and_match_the_vm() {
    let path = write_program("tiering.tr", TIERING);
    let path = path.to_str().expect("utf-8 path");

    let vm = run(&[path]);
    let jit = run(&["--jit", path]);

    assert!(vm.status.success(), "vm failed: {}", stderr(&vm));
    assert!(jit.status.success(), "jit run failed: {}", stderr(&jit));
    assert_eq!(stdout(&jit), stdout(&vm), "tiered output differs from the vm");

    if jit_backend_available() {
        // The binary drains pending compiles before exiting, so the tiered log
        // is complete even when a compile outlives the call that queued it.
        let log = stderr(&jit);
        for function in ["fib", "loopSum"] {
            assert!(
                log.contains(&format!("tiered '{}'", function)),
                "'{}' should have been tiered: {}",
                function,
                log
            );
        }
        assert!(!log.contains("falling back"), "tiering must not fall back: {}", log);
    }
}

/// A loop that crosses the hot threshold mid-iteration: the background compile
/// must not disturb the running loop, and the output must be byte-identical to
/// the VM whether the entry lands mid-loop or between calls.
#[test]
fn a_loop_that_tiers_mid_execution_matches_the_vm() {
    const LOOP: &str = r#"
public fn sumTo(n: int): int {
    var total: int = 0;
    var i: int = 0;
    while (i < n) {
        total = total + i;
        i = i + 1;
    }
    return total;
}

public fn main(): void {
    io::println(sumTo(60000));
}
"#;
    let path = write_program("loop_tiering.tr", LOOP);
    let path = path.to_str().expect("utf-8 path");

    let vm = run(&[path]);
    let jit = run(&["--jit", path]);

    assert!(vm.status.success(), "vm failed: {}", stderr(&vm));
    assert!(jit.status.success(), "jit run failed: {}", stderr(&jit));
    assert_eq!(stdout(&jit), stdout(&vm), "mid-loop tiering changed the output");

    if jit_backend_available() {
        let log = stderr(&jit);
        assert!(log.contains("tiered 'sumTo'"), "sumTo should have been tiered: {}", log);
        assert!(!log.contains("falling back"), "tiering must not fall back: {}", log);
    }
}
