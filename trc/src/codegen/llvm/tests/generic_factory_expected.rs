//! A generic factory whose type argument is unbound builds the `Variant`
//! specialization (the VM's dynamic default). When that object is later used
//! through a statically declared specialization, method dispatch must follow
//! the object's runtime vtable instead of the declared layout. These tests
//! cover the three ways the factory result reaches a typed receiver: a local,
//! a parameter, and a field.

use super::compile_program_to_ir_compat;

const BOX: &str = r#"
    public class Box<T> {
        private T value;
        public fn init() { }
        public fn setValue(v: T): void { this.value = v; }
        public fn getValue(): T { return this.value; }
    }
    public fn makeBox<T>(): Box<T> {
        let b: Box<T> = new Box<T>();
        return b;
    }
"#;

/// The dispatch switch must compare the object's vtable against both the
/// declared specialization and the one the factory actually built, and call
/// each with its own signature.
fn assert_runtime_dispatch(f: &str) {
    assert!(
        f.contains("@_vtable_Box__Variant") && f.contains("@_vtable_Box__int"),
        "dispatch must switch on both specialization vtables:\n{}",
        f
    );
    assert!(
        f.contains("call i32 @Box__int_getValue"),
        "must call the declared specialization:\n{}",
        f
    );
    assert!(
        f.contains("call { i64, ptr } @Box__Variant_getValue"),
        "must call the specialization the factory built:\n{}",
        f
    );
    assert!(
        f.contains("gdispatch.result"),
        "dispatch must merge the specialization results:\n{}",
        f
    );
}

fn function_ir<'a>(ir: &'a str, name: &str) -> &'a str {
    let needle = format!("@{}(", name);
    let mut from = 0;
    let start = loop {
        let i = ir[from..]
            .find(&needle)
            .unwrap_or_else(|| panic!("function '{}' not found", name))
            + from;
        let line_start = ir[..i].rfind('\n').map(|x| x + 1).unwrap_or(0);
        if ir[line_start..i].contains("define ") {
            break i;
        }
        from = i + needle.len();
    };
    let f = &ir[start..];
    &f[..f.find("\n}").unwrap_or(f.len())]
}

/// Factory result assigned to a typed local, then used.
#[test]
fn factory_result_in_typed_local_dispatches_on_runtime_vtable() {
    let source = format!(
        "{}\n public fn main(): void {{\n    let b: Box<int> = makeBox();\n    let v: int = b.getValue();\n}}\n",
        BOX
    );
    let ir = compile_program_to_ir_compat(&source).expect("compile local case");
    assert!(
        ir.contains("call ptr @makeBox__Variant"),
        "the unbound factory still builds the Variant specialization:\n{}",
        ir
    );
    assert_runtime_dispatch(function_ir(&ir, "main"));
}

/// Factory result passed to a typed parameter, then used inside the callee.
#[test]
fn factory_result_in_typed_parameter_dispatches_on_runtime_vtable() {
    let source = format!(
        "{}\n public fn consume(b: Box<int>): int {{\n    return b.getValue();\n}}\n public fn main(): void {{\n    let v: int = consume(makeBox());\n}}\n",
        BOX
    );
    let ir = compile_program_to_ir_compat(&source).expect("compile parameter case");
    assert_runtime_dispatch(function_ir(&ir, "consume"));
}

/// Factory result stored in a typed field, then used through that field.
#[test]
fn factory_result_in_typed_field_dispatches_on_runtime_vtable() {
    let source = format!(
        "{}\n public class Holder {{\n    public Box<int> box;\n    public fn init() {{ this.box = makeBox(); }}\n    public fn use(): int {{ return this.box.getValue(); }}\n}}\n public fn main(): void {{\n    let h = new Holder();\n    let v: int = h.use();\n}}\n",
        BOX
    );
    let ir = compile_program_to_ir_compat(&source).expect("compile field case");
    assert_runtime_dispatch(function_ir(&ir, "Holder_use"));
}
