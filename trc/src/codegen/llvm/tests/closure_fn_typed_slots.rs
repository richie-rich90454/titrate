use super::compile_program_to_ir;

/// Storing a capturing closure in a `fn(...): R`-typed local must keep the
/// capture word: a trampoline-only value cannot reconstruct the environment.
#[test]
fn closure_into_fn_typed_local_keeps_capture() {
    let ir = compile_program_to_ir(
        r#"
        public fn main(): void {
            let captured = 10;
            let f: fn(int): int = fn(x: int): int { return x + captured; };
            io::println(Integer.toString(f(1)));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("store { ptr, ptr }"),
        "fn-typed local must hold the fat closure pair:\n{}",
        ir
    );
    assert!(
        !ir.contains("cast.struct.ptr"),
        "the capture word must not be dropped:\n{}",
        ir
    );
}

/// A closure assigned to a fn-typed field keeps both words in the field slot.
#[test]
fn closure_into_fn_typed_field_keeps_capture() {
    let ir = compile_program_to_ir(
        r#"
        class Holder {
            public fn(int): int f;
            public fn init() {}
        }
        public fn main(): void {
            let captured = 10;
            let h = new Holder();
            h.f = fn(x: int): int { return x + captured; };
            io::println(Integer.toString(h.f(1)));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains("cast.struct.ptr"),
        "the field store must not drop the capture word:\n{}",
        ir
    );
    assert!(
        ir.contains("fnfield.capture"),
        "the call must forward the capture word:\n{}",
        ir
    );
}

/// A closure passed to a fn-typed parameter keeps both words in the slot.
#[test]
fn closure_into_fn_typed_parameter_keeps_capture() {
    let ir = compile_program_to_ir(
        r#"
        fn apply(g: fn(int): int, x: int): int {
            return g(x);
        }
        public fn main(): void {
            let captured = 10;
            io::println(Integer.toString(apply(fn(x: int): int { return x + captured; }, 1)));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains("cast.struct.ptr"),
        "the parameter binding must not drop the capture word:\n{}",
        ir
    );
    assert!(
        ir.contains("closure.call"),
        "expected an indirect closure call:\n{}",
        ir
    );
}

/// A capturing closure stored in a container and read back into a fn-typed
/// local must keep its capture word through the native value round trip.
#[test]
fn closure_round_trip_through_container_keeps_capture() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::ArrayList;
        public fn main(): void {
            let captured = 10;
            let list: ArrayList<fn(int): int> = new ArrayList<fn(int): int>();
            list.add(fn(x: int): int { return x + captured; });
            let f: fn(int): int = list.get(0);
            io::println(Integer.toString(f(1)));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains("cast.fatptr.obj"),
        "reading a closure back must not rebuild it from the trampoline word alone:\n{}",
        ir
    );
}

/// A closure stored through a generic type parameter slot (erased to a bare
/// pointer) must still survive: the generic slot is the same storage.
#[test]
fn closure_into_generic_field_slot_keeps_capture() {
    let ir = compile_program_to_ir(
        r#"
        class Box<T> {
            public T f;
            public fn init(x: T) { this.f = x; }
            public fn get(): T { return this.f; }
        }
        public fn main(): void {
            let captured = 10;
            let b = new Box<fn(int): int>(fn(x: int): int { return x + captured; });
            let f: fn(int): int = b.get();
            io::println(Integer.toString(f(1)));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains("cast.struct.ptr"),
        "the generic field store must not drop the capture word:\n{}",
        ir
    );
}

/// A closure stored into a generic function's local of type parameter T.
#[test]
fn closure_into_generic_local_slot_keeps_capture() {
    let ir = compile_program_to_ir(
        r#"
        fn store<T>(x: T): T {
            let f: T = x;
            return f;
        }
        public fn main(): void {
            let captured = 10;
            let g: fn(int): int = store(fn(x: int): int { return x + captured; });
            io::println(Integer.toString(g(1)));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains("cast.struct.ptr"),
        "the generic local store must not drop the capture word:\n{}",
        ir
    );
}
