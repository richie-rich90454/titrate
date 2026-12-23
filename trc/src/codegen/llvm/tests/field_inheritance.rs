use super::*;
use crate::analyzer;
use crate::ast::Declaration;
use crate::lexer;
use crate::parser;

/// Mirror `compile_program`'s ordering: every class is registered and compiled
/// before any function body, so field resolution sees all subclasses. The
/// shared `compile_program_to_ir` compiles classes only on demand, which would
/// hide sibling subclasses that `main` never instantiates.
fn compile_full(source: &str) -> Result<String, String> {
    let tokens = lexer::tokenize(source).map_err(|e| format!("tokenize: {}", e))?;
    let ast = parser::parse(tokens).map_err(|e| format!("parse: {}", e))?;
    let typed = analyzer::analyze(&ast).map_err(|e| format!("analyze: {:?}", e))?;
    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "field_inheritance");
    backend.declare_natives();

    let classes: Vec<_> = typed
        .declarations
        .iter()
        .filter_map(|d| match d {
            Declaration::Class(c) if c.type_params.is_empty() => Some(c.clone()),
            _ => None,
        })
        .collect();
    for c in &classes {
        backend.class_decls.insert(c.name.clone(), c.clone());
        backend.register_class_skeleton(c)?;
    }
    for c in &classes {
        backend.compile_class_decl(c)?;
    }
    for d in &typed.declarations {
        if let Declaration::Function(f) = d {
            if f.name != "main" && f.type_params.is_empty() {
                backend.function_decls.insert(f.name.clone(), f.clone());
                backend.compile_function(f)?;
            }
        }
    }
    let main = typed
        .declarations
        .iter()
        .find_map(|d| match d {
            Declaration::Function(f) if f.name == "main" => Some(f),
            _ => None,
        })
        .ok_or("no main")?;
    backend.compile_main(main)?;
    backend
        .module
        .verify()
        .map_err(|e| format!("verify: {}", e))?;
    Ok(backend.module.print_to_string().to_string())
}

/// A field declared only on a subclass must be readable through a base-typed
/// reference, like the VM's name-keyed field map. Before the fallback this was
/// a hard codegen error (`field 'x' not found in class 'Base'`).
#[test]
fn base_typed_reference_reads_subclass_field() {
    let ir = compile_full(
        r#"
        class Base {}
        class Sub extends Base {
            public int x;
            public fn init() { this.x = 7; }
        }
        public fn main(): void {
            let b: Base = new Sub();
            io::println(Integer.toString(b.x));
        }
        "#,
    )
    .expect("read of a subclass field through a base-typed reference must compile");
    assert!(ir.contains("@main("), "main must be emitted:\n{}", ir);
}

/// When two subclasses declare the same field at different slots, no single
/// GEP is valid. The codegen must dispatch on the runtime vtable and merge the
/// branches with a phi, matching the VM's dynamic resolution.
#[test]
fn ambiguous_subclass_field_dispatches_on_runtime_vtable() {
    let ir = compile_full(
        r#"
        class Base {}
        class Sub1 extends Base {
            public int a;
            public int x;
            public fn init() { this.a = 1; this.x = 11; }
        }
        class Sub2 extends Base {
            public int x;
            public fn init() { this.x = 22; }
        }
        public fn main(): void {
            let b: Base = new Sub1();
            io::println(Integer.toString(b.x));
        }
        "#,
    )
    .expect("ambiguous subclass field must dispatch at runtime");
    assert!(
        ir.contains("field.dyn.is.Sub1") && ir.contains("field.dyn.is.Sub2"),
        "each candidate subclass must be tested by vtable:\n{}",
        ir
    );
    assert!(
        ir.contains("field.dyn = phi"),
        "the dispatched loads must merge through a phi:\n{}",
        ir
    );
}

/// When every subclass places the field at the same slot, a single GEP is
/// enough: no runtime dispatch is emitted.
#[test]
fn shared_subclass_field_slot_emits_no_dispatch() {
    let ir = compile_full(
        r#"
        class Base {}
        class Sub1 extends Base { public int x; }
        class Sub2 extends Base { public int x; }
        public fn main(): void {
            let b: Base = new Sub1();
            io::println(Integer.toString(b.x));
        }
        "#,
    )
    .expect("a shared slot must resolve statically");
    assert!(
        !ir.contains("field.dyn"),
        "nothing to dispatch when all subclasses agree on the slot:\n{}",
        ir
    );
}

/// Writing a subclass field through a base-typed reference must resolve the
/// field the same way the read path does, even though `assign.rs` owns the
/// store. Before the fix it hard-errored at `field_index`.
#[test]
fn base_typed_reference_writes_subclass_field() {
    let ir = compile_full(
        r#"
        class Base {}
        class Sub extends Base { public int x; }
        public fn main(): void {
            let b: Base = new Sub();
            b.x = 5;
            io::println(Integer.toString(b.x));
        }
        "#,
    )
    .expect("write of a subclass field through a base-typed reference must compile");
    assert!(ir.contains("store.gep"), "expected a field store:\n{}", ir);
}

/// Two subclasses placing the written field at different slots cannot share a
/// single GEP: the store must branch on the runtime vtable and store into the
/// matching layout, like the read dispatcher.
#[test]
fn ambiguous_subclass_field_store_dispatches_on_runtime_vtable() {
    let ir = compile_full(
        r#"
        class Base {}
        class Sub1 extends Base {
            public int a;
            public int x;
            public fn init() { this.a = 1; this.x = 11; }
        }
        class Sub2 extends Base {
            public int x;
            public fn init() { this.x = 22; }
        }
        public fn main(): void {
            let b: Base = new Sub1();
            b.x = 5;
            io::println(Integer.toString(b.x));
        }
        "#,
    )
    .expect("ambiguous subclass field store must dispatch at runtime");
    assert!(
        ir.contains("field.dyn.store.is.Sub1") && ir.contains("field.dyn.store.is.Sub2"),
        "each candidate subclass must be tested by vtable before storing:\n{}",
        ir
    );
}
