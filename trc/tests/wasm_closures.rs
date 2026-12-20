//! Parity tests for closures: definition, invocation and capture.

mod wasm_common;

use wasm_common::assert_parity;

#[test]
fn closure_arrow_basic() {
    assert_parity(
        r#"
public fn main(): void {
    let f = fn(x: int): int => x + 1;
    io::println(Integer.toString(f(5)));
    io::println(Integer.toString(f(41)));
}
"#,
    );
}

#[test]
fn closure_block_body() {
    assert_parity(
        r#"
public fn main(): void {
    let sq = fn(x: int): int { return x * x; };
    io::println(Integer.toString(sq(7)));
}
"#,
    );
}

#[test]
fn closure_capture() {
    assert_parity(
        r#"
public fn main(): void {
    let n = 10;
    let f = fn(x: int): int => x + n;
    io::println(Integer.toString(f(5)));
}
"#,
    );
}

#[test]
fn closure_captures_closure() {
    assert_parity(
        r#"
public fn main(): void {
    let base = 100;
    let g = fn(x: int): int => x + base;
    let h = fn(x: int): int => g(x) * 2;
    io::println(Integer.toString(h(5)));
}
"#,
    );
}

#[test]
fn closure_stored_in_field() {
    assert_parity(
        r#"
public class Box {
    public fn(int): int f;

    public fn init(f: fn(int): int) {
        this.f = f;
    }

    public fn run(x: int): int {
        return this.f(x);
    }
}

public fn main(): void {
    let b = new Box(fn(x: int): int => x * 2);
    io::println(Integer.toString(b.run(21)));
}
"#,
    );
}

#[test]
fn generic_class_fn_field() {
    assert_parity(
        r#"
public class Box<T> {
    public fn(T): T f;

    public fn init(f: fn(T): T) {
        this.f = f;
    }

    public fn run(x: T): T {
        return this.f(x);
    }
}

public fn main(): void {
    let b = new Box<int>(fn(x: int): int => x * 3);
    io::println(Integer.toString(b.run(7)));
}
"#,
    );
}

#[test]
fn two_closures_same_signature() {
    assert_parity(
        r#"
public fn pick(which: bool, x: int): int {
    let inc = fn(v: int): int => v + 1;
    let dbl = fn(v: int): int => v * 2;
    let f = which ? inc : dbl;
    return f(x);
}

public fn main(): void {
    io::println(Integer.toString(pick(true, 10)));
    io::println(Integer.toString(pick(false, 10)));
}
"#,
    );
}

#[test]
fn higher_order_return_called() {
    assert_parity(
        r#"
public fn make(n: int): fn(int): int {
    return fn(x: int): int => x + n;
}

public fn main(): void {
    io::println(Integer.toString(make(10)(5)));
}
"#,
    );
}

#[test]
fn closure_two_params() {
    assert_parity(
        r#"
public fn main(): void {
    let add = fn(a: int, b: int): int => a + b;
    io::println(Integer.toString(add(20, 22)));
}
"#,
    );
}
