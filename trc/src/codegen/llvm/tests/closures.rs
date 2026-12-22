use super::compile_program_to_ir;

/// A closure created inside a loop makes its capture cell the variable's
/// canonical slot: the declaration and every loop-carried read/write target
/// the cell, so state accumulates across iterations without a seed-once flag.
#[test]
fn loop_closure_capture_cell_is_the_variable_slot() {
    let ir = compile_program_to_ir(
        r#"
        public fn main(): void {
            var a = 0;
            var i = 0;
            while (i < 3) {
                let g = fn(): void { a = a + 1; };
                g();
                i = i + 1;
            }
            io::println(Integer.toString(a));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains(".seeded"),
        "a capture cell must not need a runtime seed flag:\n{}",
        ir
    );
    assert!(
        ir.contains("store i32 0, ptr %_closure_0.capture0.cell"),
        "the variable's declaration store must target the capture cell:\n{}",
        ir
    );
    assert!(
        ir.contains("load i32, ptr %_closure_0.capture0.cell"),
        "loop-carried reads must go through the capture cell:\n{}",
        ir
    );
}

/// Capturing a fn-typed parameter in one branch must not leave a sibling
/// branch reading an unseeded cell. The parameter's slot is rewritten to the
/// cell, so both branches and the closure share one initialized slot.
#[test]
fn closure_capturing_fn_param_shares_cell_with_sibling_branch() {
    let ir = compile_program_to_ir(
        r#"
        fn choose(f: fn(int): int, flag: bool, x: int): int {
            if (flag) {
                let g = fn(y: int): int { return f(y); };
                return g(x);
            } else {
                return f(x);
            }
        }
        fn twice(n: int): int { return n * 2; }
        public fn main(): void {
            io::println(Integer.toString(choose(twice, true, 3)));
            io::println(Integer.toString(choose(twice, false, 4)));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains(".seeded"),
        "no capture site may depend on a runtime seed flag:\n{}",
        ir
    );
    assert!(
        ir.contains("store { ptr, ptr } %0, ptr %_closure_0.capture0.cell"),
        "the fn parameter must be stored into the capture cell:\n{}",
        ir
    );
    let else_block = ir
        .split("if.else:")
        .nth(1)
        .expect("expected an else block");
    assert!(
        else_block.contains("_closure_0.capture0.cell"),
        "the sibling branch must read the same initialized cell:\n{}",
        ir
    );
}

/// Two closures capturing the same fn parameter reuse one cell instead of
/// allocating a second, unseeded one.
#[test]
fn two_closures_capturing_same_fn_param_share_one_cell() {
    let ir = compile_program_to_ir(
        r#"
        fn pair(f: fn(int): int, x: int): int {
            let a = fn(y: int): int { return f(y); };
            let b = fn(y: int): int { return f(y) + 1; };
            return a(x) + b(x);
        }
        fn twice(n: int): int { return n * 2; }
        public fn main(): void {
            io::println(Integer.toString(pair(twice, 3)));
        }
    "#,
    )
    .expect("IR should succeed");
    let cell_allocs = ir
        .lines()
        .filter(|l| l.contains(".capture0.cell = call ptr @titrate_malloc"))
        .count();
    assert_eq!(
        cell_allocs, 1,
        "both closures must share one capture cell:\n{}",
        ir
    );
    assert!(
        !ir.contains(".seeded"),
        "neither closure may need a runtime seed flag:\n{}",
        ir
    );
}

/// Recursive higher-order code: a closure captures a fn parameter and calls
/// back into the enclosing function. It must lower to a typed indirect call.
#[test]
fn recursive_higher_order_closure_call_compiles() {
    let ir = compile_program_to_ir(
        r#"
        fn deriv(f: fn(double): double, x: double, n: int): double {
            if (n <= 0) {
                return f(x);
            }
            let prev: fn(double): double = fn(t: double): double {
                return deriv(f, t, n - 1);
            };
            return (prev(x + 0.1) - prev(x - 0.1)) / 0.2;
        }
        public fn main(): void {
            let f: fn(double): double = fn(x: double): double { return 1.0 / x; };
            io::println(Double.toString(deriv(f, 10.0, 3)));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("closure.call"),
        "expected an indirect closure call:\n{}",
        ir
    );
    assert!(
        !ir.contains(".seeded"),
        "recursive captures must not rely on a runtime seed flag:\n{}",
        ir
    );
}

/// Calling a closure held in a class field must load the closure struct from
/// the field slot and forward its capture pointer as the hidden argument.
#[test]
fn fn_field_call_forwards_capture() {
    let ir = compile_program_to_ir(
        r#"
        class Holder {
            public fn(): int f;
            public fn init() {
                let base = 40;
                this.f = fn(): int { return base + 2; };
            }
        }
        public fn main(): void {
            let h = new Holder();
            io::println(Integer.toString(h.f()));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(ir.contains("fnfield.call"), "expected an indirect field call:\n{}", ir);
    assert!(
        ir.contains("fnfield.capture"),
        "field call must forward the capture pointer:\n{}",
        ir
    );
}

/// A fn-typed field of a generic class is declared with the class's type
/// parameters (`fn(T): T`); the indirect call must use the receiver's concrete
/// types, not an opaque or default one.
#[test]
fn generic_fn_field_call_uses_concrete_types() {
    let ir = compile_program_to_ir(
        r#"
        class Box<T> {
            public fn(T): T f;
            public fn init(x: fn(T): T) { this.f = x; }
            public fn run(v: T): T { return this.f(v); }
        }
        public fn main(): void {
            let b = new Box<int>(fn(x: int): int { return x + 1; });
            io::println(Integer.toString(b.run(1)));
        }
    "#,
    )
    .expect("IR should succeed");
    let line = ir
        .lines()
        .find(|l| l.contains("fnfield.call"))
        .expect("expected an indirect field call");
    assert!(
        line.contains("i32"),
        "generic fn field call should use the concrete int type, got: {}",
        line
    );
}
