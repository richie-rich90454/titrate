// ArrayList.clone() must lower to a fresh-buffer copy, matching the VM's
// `ArrayList_clone` native: a new allocation holding a byte-for-byte copy of the
// source elements, with the length taken from the source header. These tests
// lock the lowering so a future change cannot silently alias the original
// buffer or read the wrong header field.

use super::compile_to_ir;

/// The body of `main` in emitted IR (wrapper/native functions are also in the
/// module, so call-site assertions must look at main only).
fn main_body(ir: &str) -> &str {
    let start = ir.find("define i32 @main(").expect("main");
    let rest = &ir[start..];
    let end = rest.find("\n}").unwrap_or(rest.len());
    &rest[..end]
}

/// A clone allocates its own buffer and copies the source into it.
fn assert_fresh_buffer_clone(main: &str) {
    assert!(main.contains("clone.malloc"), "clone must allocate:\n{}", main);
    assert!(
        main.contains("llvm.memcpy"),
        "clone must copy the source elements:\n{}",
        main
    );
    assert!(
        main.contains("clone.len"),
        "clone must take its length from the source header:\n{}",
        main
    );
    // The stored data pointer is the fresh allocation, never the source buffer,
    // which is what makes the clone independent of the original.
    assert!(
        main.contains("ptr %clone.malloc"),
        "clone data must point at the fresh allocation, not the source:\n{}",
        main
    );
}

#[test]
fn clone_of_two_element_int_list_copies_into_fresh_buffer() {
    let source = r#"
        public fn main(): void {
            let a: ArrayList<int> = new ArrayList<int>();
            a.add(1);
            a.add(2);
            let b: ArrayList<int> = a.clone();
        }
    "#;
    let ir = compile_to_ir(source).expect("compile int clone");
    assert_fresh_buffer_clone(main_body(&ir));
}

#[test]
fn clone_is_independent_of_the_original() {
    let source = r#"
        public fn main(): void {
            let a: ArrayList<int> = new ArrayList<int>();
            a.add(1);
            a.add(2);
            let b: ArrayList<int> = a.clone();
            b.add(3);
            b.set(0, 9);
        }
    "#;
    let ir = compile_to_ir(source).expect("compile independent clone");
    let main = main_body(&ir);
    assert_fresh_buffer_clone(main);
    // The clone's header is a separate slot from the original's, so mutating
    // `b` cannot reach `a`.
    assert!(main.contains("%a = alloca { i64, ptr }"), "{}", main);
    assert!(main.contains("%b = alloca { i64, ptr }"), "{}", main);
}

#[test]
fn clone_of_string_list_copies_into_fresh_buffer() {
    let source = r#"
        public fn main(): void {
            let a: ArrayList<string> = new ArrayList<string>();
            a.add("x");
            a.add("y");
            let b: ArrayList<string> = a.clone();
        }
    "#;
    let ir = compile_to_ir(source).expect("compile string clone");
    assert_fresh_buffer_clone(main_body(&ir));
}
