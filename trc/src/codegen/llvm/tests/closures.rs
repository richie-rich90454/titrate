use super::compile_program_to_ir;

/// A closure created inside a loop must keep its capture cell across
/// iterations: the cell is seeded from the variable once, then reused, or the
/// next iteration overwrites the closure's accumulated writes with the stale
/// stack slot.
#[test]
fn loop_closure_capture_cell_is_seeded_once() {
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
        ir.contains(".capture0.seeded"),
        "capture cell must carry a seeded flag:\n{}",
        ir
    );
    assert!(
        ir.contains("select i1") && ir.contains(".capture0.seed"),
        "capture cell must be seeded conditionally:\n{}",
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
