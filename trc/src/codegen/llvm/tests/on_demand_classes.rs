use super::*;
use crate::ast::Declaration;

/// Mirror `compile_program`'s class passes: skeletons first, then declaration
/// order. This is the ordering that used to hand a skeleton `ClassInfo` to a
/// `new B()` inside an earlier class's method.
fn compile_with_class_passes(source: &str) -> Result<String, String> {
    let tokens = lexer::tokenize(source).map_err(|e| format!("tokenize: {}", e))?;
    let ast = parser::parse(tokens).map_err(|e| format!("parse: {}", e))?;
    let typed = analyzer::analyze(&ast).map_err(|e| format!("analyze: {:?}", e))?;
    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "test");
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
                backend
                    .function_decls
                    .insert(f.name.clone(), f.clone());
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

/// A `new B()` inside a method of an earlier-declared class A must get B's
/// real vtable and constructor, not its skeleton. Otherwise B's first virtual
/// call dereferences a null vtable (native access violation).
#[test]
fn new_inside_earlier_class_method_installs_vtable_and_calls_ctor() {
    let source = r#"
        public class A {
            private B b;
            public fn init() {
                this.b = new B();
            }
            public fn ping(): int {
                return this.b.value();
            }
        }

        public class B {
            private int v;
            public fn init() {
                this.v = 42;
            }
            public fn value(): int {
                return this.v;
            }
        }

        public fn main(): void {
            let a = new A();
            io::println(Integer.toString(a.ping()));
        }
    "#;
    let ir = compile_with_class_passes(source).expect("compile");
    let a_ctor = ir[ir.find("define void @A_new(").expect("A_new")..]
        .split("\n\ndefine ")
        .next()
        .unwrap_or("");
    assert!(
        a_ctor.contains("store ptr @_vtable_B"),
        "new B() used a skeleton (no vtable store):\n{}",
        a_ctor
    );
    assert!(
        a_ctor.contains("call void @B_new("),
        "new B() skipped its constructor:\n{}",
        a_ctor
    );
}

/// Re-entrant on-demand compilation (A's ctor requests B, B's ctor requests A)
/// must terminate and leave the builder at the caller's insert block.
#[test]
fn on_demand_class_compile_preserves_insert_point() {
    let source = r#"
        public class A {
            private B b;
            public fn init() {
                this.b = new B();
            }
        }

        public class B {
            private A a;
            public fn init() {
                this.a = new A();
            }
        }

        public fn main(): void {
            let a = new A();
            if (a == null) { io::println("null"); }
        }
    "#;
    let ir = compile_with_class_passes(source).expect("compile");
    // The module must still be well formed after the nested compilation.
    assert!(ir.contains("define void @A_new("), "{}", ir);
    assert!(ir.contains("define void @B_new("), "{}", ir);
}

/// The VM tolerates arity mismatches on `new` (missing args are null, extra
/// ones are dropped); native must do the same instead of failing the call.
#[test]
fn constructor_arity_mismatch_is_tolerated() {
    let source = r#"
        public class C {
            public string v;
            public fn init(v: string) { this.v = v; }
        }

        public fn main(): void {
            let a = new C();
            let b = new C("x", 1);
            if (a == null || b == null) { io::println("null"); }
        }
    "#;
    let ir = compile_with_class_passes(source).expect("compile");
    assert!(ir.contains("define void @C_new("), "{}", ir);
}

/// Same-arity overloads with different parameter types must get distinct
/// LLVM symbols; reusing the first one makes `this` an i32 and panics.
#[test]
fn same_arity_overloads_get_distinct_symbols() {
    let source = r#"
        public class O {
            public fn set(v: int): int { return v; }
            public fn set(v: string): int { return 0; }
        }

        public fn main(): void {
            let o = new O();
            if (o == null) { io::println("null"); }
        }
    "#;
    let ir = compile_with_class_passes(source).expect("compile");
    assert!(ir.contains("define i32 @O_set("), "{}", ir);
    assert!(ir.contains("define i32 @O_set__t"), "{}", ir);
}

/// A skeleton's method order must already be the final vtable order, or a
/// virtual call made through a not-yet-compiled class indexes the wrong slot.
#[test]
fn skeleton_method_order_matches_final_vtable() {
    let source = r#"
        public class Base {
            public fn a(): int { return 1; }
            public fn b(): int { return 2; }
        }
        public class Mid extends Base {
            public fn c(): int { return 3; }
        }
        public class Leaf extends Mid {
            public fn d(): int { return 4; }
        }
        public fn main(): void { io::println("ok"); }
    "#;
    let tokens = lexer::tokenize(source).expect("tokenize");
    let ast = parser::parse(tokens).expect("parse");
    let typed = analyzer::analyze(&ast).expect("analyze");
    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "test");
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
    }
    // Mirror the real compiler: every declaration is known before the first
    // skeleton is registered.
    for c in &classes {
        backend.register_class_skeleton(c).expect("skeleton");
    }
    // Every skeleton must agree with the order the finished vtable will use.
    let skeleton_orders: Vec<(String, Vec<String>)> = classes
        .iter()
        .map(|c| {
            (
                c.name.clone(),
                backend.class_infos[&c.name].method_names.clone(),
            )
        })
        .collect();
    for c in &classes {
        backend.compile_class_decl(c).expect("compile class");
    }
    for (name, skeleton) in skeleton_orders {
        let final_order = backend.class_infos[&name].method_names.clone();
        assert_eq!(
            skeleton, final_order,
            "skeleton vtable order for '{}' drifted from the final order",
            name
        );
    }
}

/// A container read out of a field of a local object (`h.m.get(0)`) must track
/// the field slot, not a detached snapshot.
#[test]
fn field_container_get_alias_writes_back_to_field() {
    let ir = compile_with_class_passes(
        r#"
        public class Holder {
            public HashMap<int, ArrayList<int>> m;
            public fn init() {
                this.m = new HashMap<int, ArrayList<int>>();
            }
        }
        public fn main(): void {
            let h = new Holder();
            h.m.put(0, new ArrayList<int>());
            let kids: ArrayList<int> = h.m.get(0);
            kids.add(5);
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("alias.map.val"),
        "field-held map lost its write-back alias:\n{}",
        ir
    );
}

// --- Generic functions whose type parameter appears only in the return type ---

const RETURN_ONLY_GENERIC: &str = r#"
    public class Box<T> {
        public T value;
        public fn init() { }
        public fn get(): T { return this.value; }
    }
    public fn empty<T>(tag: int): Box<T> {
        let b: Box<T> = new Box<T>();
        return b;
    }
    fn first(b: Box<int>): int {
        return b.get();
    }
"#;

/// `let b: Box<int> = Box.empty(0);` must resolve: the argument types cannot
/// pin a parameter that only appears in the return type, so the VM fills it
/// with the dynamic `Variant` representation. Native codegen must do the same
/// instead of leaving the call unresolved.
#[test]
fn return_only_type_param_resolves_for_typed_local() {
    let source = format!(
        "{}{}",
        RETURN_ONLY_GENERIC,
        r#"
        public fn main(): void {
            let b: Box<int> = Box.empty(0);
            let n: int = b.get();
        }
        "#
    );
    let ir = compile_program_to_ir(&source).expect("compile Box.empty(0)");
    assert!(
        ir.contains("@empty__Variant_a1"),
        "expected empty to resolve with the VM's Variant default:\n{}",
        ir
    );
    assert!(
        ir.contains("@Box__int_get"),
        "the typed local must still dispatch Box<int> methods:\n{}",
        ir
    );
}

/// The result flows into a typed parameter: `first(Box.empty(0))`.
#[test]
fn return_only_type_param_resolves_for_typed_parameter() {
    let source = format!(
        "{}{}",
        RETURN_ONLY_GENERIC,
        r#"
        public fn main(): void {
            let n: int = first(Box.empty(0));
        }
        "#
    );
    let ir = compile_program_to_ir(&source).expect("compile first(Box.empty(0))");
    assert!(
        ir.contains("@empty__Variant_a1"),
        "expected empty to resolve with the VM's Variant default:\n{}",
        ir
    );
}

/// Explicit type arguments already select the specialization and must keep
/// working.
#[test]
fn explicit_type_args_select_the_specialization() {
    let source = format!(
        "{}{}",
        RETURN_ONLY_GENERIC,
        r#"
        public fn main(): void {
            let b: Box<int> = Box.empty<int>(0);
            let n: int = first(b);
        }
        "#
    );
    let ir = compile_program_to_ir(&source).expect("compile Box.empty<int>(0)");
    assert!(
        ir.contains("@empty__int_a1"),
        "expected a Box<int> specialization of empty:\n{}",
        ir
    );
}
