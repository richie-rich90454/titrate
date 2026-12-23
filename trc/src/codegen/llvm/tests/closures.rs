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

/// A module-qualified call must reach the overload declared by that module,
/// even when its parameter is the dynamic `Variant` and another module has an
/// exact-typed function of the same name. `String.valueOf(42)` used to bind
/// `Integer.valueOf(int)` and return the int unchanged.
#[test]
fn module_qualified_call_prefers_own_variant_overload() {
    use crate::ast::{Access, Expr, FnDecl, Literal, Param, Span, Type};
    use crate::codegen::llvm::LlvmBackend;
    use inkwell::context::Context;

    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "module_scope");
    let variant_ty = context.struct_type(
        &[
            context.i64_type().into(),
            context.ptr_type(Default::default()).into(),
        ],
        false,
    );
    let own = backend.module.add_function(
        "valueOf",
        variant_ty.fn_type(&[variant_ty.into()], false),
        None,
    );
    let foreign = backend.module.add_function(
        "valueOf__tint",
        context.i32_type().fn_type(&[context.i32_type().into()], false),
        None,
    );
    backend.module_fn_typed.insert(
        (
            "tt.lang.String".to_string(),
            "valueOf".to_string(),
            vec!["Variant".to_string()],
        ),
        own,
    );
    // The flat bare-name table holds another module's exact int overload.
    backend
        .fn_typed
        .insert(("valueOf".to_string(), vec!["int".to_string()]), foreign);
    backend.fn_decl_symbols.push((
        FnDecl {
            access: Access::Public,
            name: "valueOf".to_string(),
            type_params: Vec::new(),
            params: vec![Param {
                name: "value".to_string(),
                typ: Type::simple("Variant"),
            }],
            return_type: Some(Type::simple("string")),
            body: Vec::new(),
            sugar: false,
            is_async: false,
            where_clause: Vec::new(),
            span: Span::unknown(),
        },
        "valueOf".to_string(),
    ));

    let dummy = backend
        .module
        .add_function("dummy", context.void_type().fn_type(&[], false), None);
    backend
        .builder
        .position_at_end(context.append_basic_block(dummy, "entry"));
    let callee = Expr::MemberAccess(
        Box::new(Expr::Identifier("String".to_string(), Span::unknown())),
        "valueOf".to_string(),
        Span::unknown(),
    );
    backend
        .compile_call(
            &callee,
            &[Expr::Literal(Literal::Int(42), Span::unknown())],
        )
        .expect("valueOf call should compile");
    backend.builder.build_return(None).expect("return");

    let ir = backend.module.print_to_string().to_string();
    assert!(
        ir.contains("call { i64, ptr } @valueOf("),
        "the String module's Variant overload must be called:\n{}",
        ir
    );
    assert!(
        !ir.contains("call i32 @valueOf__tint"),
        "Integer's int overload must not be selected:\n{}",
        ir
    );
}

/// Function values used as container keys compare by code index and captured
/// cells. The native bridge reconstructs a closure's captures from one capture
/// word, so a heap-address capture word (the capture buffer's identity) must
/// count as the same environment, while a word carrying only a captured value
/// must not make two distinct instances equal.
#[test]
fn closure_map_keys_compare_by_code_and_captured_environment() {
    use crate::bytecode::value::{values_eq, Value};
    use std::cell::RefCell;
    use std::rc::Rc;

    // Native-marshalled closures carry a code address, not a u16 VM index.
    let code = u16::MAX as usize + 7;
    let cell = Rc::new(RefCell::new(Value::Long(0x1000)));
    let a = Value::Closure {
        func_idx: code,
        upvalues: Box::new(vec![cell.clone()]),
    };
    let same = Value::Closure {
        func_idx: code,
        upvalues: Box::new(vec![cell]),
    };
    assert!(values_eq(&a, &same), "same code and cells must be equal");

    let other_code = Value::Closure {
        func_idx: code + 1,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(0x1000)))]),
    };
    assert!(!values_eq(&a, &other_code), "different code must not be equal");

    let other_cell = Value::Closure {
        func_idx: code,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(0x2000)))]),
    };
    assert!(
        !values_eq(&a, &other_cell),
        "different captured cells must not be equal"
    );

    // Two distinct instances at the same site over equal-valued captures hold
    // equal small capture words. A small word is a value, not an identity, so
    // the instances stay distinct instead of colliding in a map.
    let equal_captures_a = Value::Closure {
        func_idx: code,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(10)))]),
    };
    let equal_captures_b = Value::Closure {
        func_idx: code,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(10)))]),
    };
    assert!(
        !values_eq(&equal_captures_a, &equal_captures_b),
        "equal-valued captures must not make two closure instances equal"
    );

    // The capture buffer address is the closure's identity: the same closure
    // round-tripped through the ABI keeps its address and compares equal.
    let buffer = 0x1400_0000_1234_i64;
    let round_trip_a = Value::Closure {
        func_idx: code,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(buffer)))]),
    };
    let round_trip_b = Value::Closure {
        func_idx: code,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(buffer)))]),
    };
    assert!(
        values_eq(&round_trip_a, &round_trip_b),
        "the same closure round-tripped through the ABI must be equal"
    );

    // A non-capturing closure keeps a zero capture word; two instances at one
    // site are equal, matching the VM's empty upvalue list.
    let noncapturing_a = Value::Closure {
        func_idx: code,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(0)))]),
    };
    let noncapturing_b = Value::Closure {
        func_idx: code,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(0)))]),
    };
    assert!(values_eq(&noncapturing_a, &noncapturing_b));

    // A VM closure (u16 code index) keeps strict cell identity even when two
    // cells hold equal values.
    let vm_a = Value::Closure {
        func_idx: 3,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(1)))]),
    };
    let vm_b = Value::Closure {
        func_idx: 3,
        upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(1)))]),
    };
    assert!(
        !values_eq(&vm_a, &vm_b),
        "VM closures must compare captured cells by identity"
    );
}

/// A `{ fn_ptr, capture }` function value crossing a value-typed slot must keep
/// both words as TV_CLOSURE. Marshalling it as a string stores `fn_ptr` as the
/// length, the runtime rejects it and the closure collapses to an empty string
/// (every closure key then collides).
#[test]
fn fn_value_marshals_as_closure_not_string() {
    use crate::ast::Type;
    use crate::codegen::llvm::native_bridge;
    use inkwell::context::Context;
    use inkwell::AddressSpace;

    let ctx = Context::create();
    let module = ctx.create_module("closure-marshal");
    let builder = ctx.create_builder();
    let f = module.add_function("host", ctx.void_type().fn_type(&[], false), None);
    builder.position_at_end(ctx.append_basic_block(f, "entry"));

    let ptr = ctx.ptr_type(AddressSpace::default());
    let pair_ty = ctx.struct_type(&[ptr.into(), ptr.into()], false);
    let pair = pair_ty.const_named_struct(&[
        ptr.const_null().into(),
        ptr.const_null().into(),
    ]);
    native_bridge::marshal_to_titrate(&ctx, &builder, pair.into(), &Type::simple("string"))
        .expect("function value must marshal");
    builder.build_return(None).expect("return");

    let ir = module.print_to_string().to_string();
    assert!(
        ir.contains("{ i32 22, i32 0, [16 x i8] zeroinitializer }"),
        "function value must marshal as TV_CLOSURE (22), not TV_STRING (12):\n{}",
        ir
    );
}
