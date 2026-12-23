use super::compile_program_to_ir;

/// Slice one function definition out of the module IR.
fn function_ir<'a>(ir: &'a str, name: &str) -> &'a str {
    let needle = format!("@{}(", name);
    let start = ir
        .find(&needle)
        .unwrap_or_else(|| panic!("function '{}' not found:\n{}", name, ir));
    let start = ir[..start].rfind("define ").unwrap_or(start);
    let rest = &ir[start..];
    &rest[..rest.find("\n}").map(|i| i + 2).unwrap_or(rest.len())]
}

/// An interface default method with a generic parameter shares one erased
/// `ptr` callee ABI. A closure passed as `U` was truncated to its trampoline
/// word and the returned value rebuilt as `{ trampoline, null }`, crashing the
/// native binary. The call must instead dispatch to a specialization whose
/// parameter is the real fat pair.
#[test]
fn generic_interface_default_keeps_closure_argument() {
    let ir = compile_program_to_ir(
        r#"
        interface Keep { fn keep<U>(x: U): U { let slot: U = x; return slot; } }
        class K implements Keep {}
        public fn main(): void {
            let captured: int = 10;
            let k: Keep = new K();
            let f: fn(int): int = k.keep(fn(x: int): int { return x + captured; });
            io::println("iface=" + Integer.toString(f(1)));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("K_ifacedef_keep__fn__int__int"),
        "the default must be specialized for the deduced type argument:\n{}",
        ir
    );
    assert!(
        !ir.contains("cast.fatptr.capture"),
        "the returned fat pair must not be rebuilt with a null capture:\n{}",
        ir
    );
    let call_line = ir
        .lines()
        .find(|l| l.contains("@K_ifacedef_keep__fn__int__int("))
        .expect("specialized call");
    assert!(
        call_line.contains("{ ptr, ptr }"),
        "the closure must cross as the fat pair, not a bare pointer:\n{}",
        call_line
    );
}

/// The same erased ABI also broke a default that returns its generic
/// parameter after calling a closure parameter: the returned closure lost its
/// capture. The specialized body keeps both words and can call the closure.
#[test]
fn generic_interface_default_calls_closure_parameter() {
    let ir = compile_program_to_ir(
        r#"
        interface Apply {
            fn run<U>(x: U, f: fn(int): int): U {
                let y: int = f(1);
                return x;
            }
        }
        class A implements Apply {}
        public fn main(): void {
            let captured: int = 7;
            let a: Apply = new A();
            let g: fn(int): int = a.run(
                fn(v: int): int { return v + captured; },
                fn(v: int): int { return v * 2; }
            );
            io::println("apply=" + Integer.toString(g(5)));
        }
    "#,
    )
    .expect("IR should succeed");
    let name = "A_ifacedef_run__fn__int__int";
    let body = function_ir(&ir, name);
    assert!(
        body.contains("closure.call"),
        "the specialized default must call the closure parameter:\n{}",
        body
    );
    assert!(
        !ir.contains("cast.fatptr.capture"),
        "the returned fat pair must not be rebuilt with a null capture:\n{}",
        ir
    );
}
