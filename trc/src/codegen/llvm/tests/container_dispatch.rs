use super::*;
use crate::ast::{ClassDecl, Declaration, Type};

/// Parse the first class declaration in `source`.
fn parse_class(source: &str) -> ClassDecl {
    let tokens = lexer::tokenize(source).expect("tokenize template");
    let ast = parser::parse(tokens).expect("parse template");
    ast.declarations
        .into_iter()
        .find_map(|d| match d {
            Declaration::Class(c) => Some(c),
            _ => None,
        })
        .expect("template class")
}

fn arraylist_template() -> ClassDecl {
    parse_class(
        r#"
        class ArrayList<T> {
            public fn ArrayList() {}
            public fn get(index: int): T { return null; }
            public fn remove(index: int): T { return null; }
            public fn remove(element: T): bool { return false; }
            public fn equals(other: Variant): bool { return false; }
        }
        "#,
    )
}

fn hashmap_template() -> ClassDecl {
    parse_class(
        r#"
        class HashMap<K, V> {
            public fn HashMap() {}
            public fn get(key: K): V { return null; }
            public fn compute(key: K, remapper: fn(K, V): V): V { return null; }
        }
        "#,
    )
}

fn backend_with<'ctx>(
    context: &'ctx Context,
    name: &str,
    class: ClassDecl,
) -> LlvmBackend<'ctx> {
    let mut backend = LlvmBackend::new(context, "container_dispatch");
    backend.declare_natives();
    backend.class_decls.insert(name.to_string(), class);
    backend
}

/// The VM only dispatches `ArrayList.remove` to the index-based native for an
/// Int/Long argument; a non-index argument reaches the `.tr` overload. The
/// native codegen rule must agree, and must keep the native for an index.
#[test]
fn arraylist_remove_object_prefers_class_but_index_prefers_native() {
    let context = Context::create();
    let mut backend = backend_with(&context, "ArrayList", arraylist_template());
    let ty = Type::generic("ArrayList", vec![Type::simple("string")]);
    assert!(
        backend.container_prefers_class_method(&ty, "remove", false),
        "remove(Object) must fall through to the .tr overload"
    );
    assert!(
        !backend.container_prefers_class_method(&ty, "remove", true),
        "remove(index) must stay on the native"
    );
    // `get` is native-handled by the VM, so it keeps the fast path.
    assert!(!backend.container_prefers_class_method(&ty, "get", true));
    // `equals` has no native arm in the VM dispatcher.
    assert!(backend.container_prefers_class_method(&ty, "equals", false));
}

/// `HashMap.compute` has no native in the VM dispatcher, so the compiled
/// wrapper method must run; `get` is native-handled and must not.
#[test]
fn hashmap_compute_prefers_class_but_get_prefers_native() {
    let context = Context::create();
    let mut backend = backend_with(&context, "HashMap", hashmap_template());
    let ty = Type::generic(
        "HashMap",
        vec![Type::simple("string"), Type::simple("int")],
    );
    assert!(backend.container_prefers_class_method(&ty, "compute", false));
    assert!(!backend.container_prefers_class_method(&ty, "get", false));
}

/// The ported rule is the VM's: a method is native only when the VM's builtin
/// dispatcher has an arm for it, and `remove` only for an index argument.
#[test]
fn vm_native_container_method_rule() {
    assert!(LlvmBackend::vm_native_handles_container_method("ArrayList", "get", true));
    assert!(LlvmBackend::vm_native_handles_container_method("ArrayList", "remove", true));
    assert!(!LlvmBackend::vm_native_handles_container_method("ArrayList", "remove", false));
    assert!(!LlvmBackend::vm_native_handles_container_method("ArrayList", "equals", false));
    assert!(LlvmBackend::vm_native_handles_container_method("HashMap", "get", false));
    assert!(!LlvmBackend::vm_native_handles_container_method("HashMap", "compute", false));
    assert!(!LlvmBackend::vm_native_handles_container_method("HashMap", "equals", false));
}

/// The VM handles `ArrayList.get` natively, so its fast path must stay: no
/// wrapper dispatch is introduced for it.
#[test]
fn arraylist_get_stays_native() {
    let source = r#"
        public fn main(): void {
            let l: ArrayList<int> = new ArrayList<int>();
            l.add(7);
            let x: int = l.get(0);
        }
    "#;
    let ir = compile_to_ir(source).expect("compile get");
    assert!(
        ir.contains("titrate_array_get_int"),
        "get must stay on the typed native fast path:\n{}",
        ir
    );
}

/// The body of `main` in emitted IR. Wrapper methods are always compiled into
/// the module, so call-site assertions must look at main, not the whole module.
fn main_body(ir: &str) -> &str {
    let start = ir.find("define i32 @main(").expect("main");
    let rest = &ir[start..];
    let end = rest.find("\n}").unwrap_or(rest.len());
    &rest[..end]
}

/// A list `set` whose value argument grows the same list must reload the
/// receiver header after the argument. A header loaded first still points at
/// the pre-growth backing buffer, so the write lands in the discarded buffer
/// (AvlTree's `this.right.set(n, this.insertNode(...))` silently lost the
/// child and lookups returned null).
#[test]
fn arraylist_set_reloads_receiver_after_growing_argument() {
    let source = r#"
        public fn main(): void {
            let l: ArrayList<int> = new ArrayList<int>();
            l.add(1);
            let grow = fn(): int { l.add(9); return 5; };
            l.set(0, grow());
        }
    "#;
    let ir = compile_to_ir(source).expect("compile set with growing argument");
    let main = main_body(&ir);
    let grow = main.find("grow").expect("grow call");
    let reload = main.find("container.reload").expect("receiver reload");
    assert!(
        grow < reload,
        "the receiver must be reloaded after the argument grows it:\n{}",
        main
    );
}

/// An index remove lowers through the native index path, never through the
/// element overload.
#[test]
fn arraylist_remove_index_stays_native() {
    let source = r#"
        public fn main(): void {
            let l: ArrayList<int> = new ArrayList<int>();
            l.add(7);
            let removed: int = l.remove(0);
        }
    "#;
    let ir = compile_to_ir(source).expect("compile remove(index)");
    assert!(
        ir.contains("ArrayList_removeAt"),
        "an index remove must reach the native:\n{}",
        ir
    );
    assert!(
        !main_body(&ir).contains("@ArrayList__int_remove"),
        "an index remove must not run the element overload:\n{}",
        main_body(&ir)
    );
}
