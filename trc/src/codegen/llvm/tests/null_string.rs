use super::compile_program_to_ir_compat;

/// The `{ i64, ptr }` null sentinel that a null string materialises to.
const SENTINEL: &str = "@.titrate.null.sentinel";

/// A null string local must be the one null representation, not the text that
/// `toString(null)` would render. It used to be stored as the string "0",
/// so `v == null` was false natively while the VM said true.
#[test]
fn null_string_local_compares_equal_to_null() {
    let ir = compile_program_to_ir_compat(
        r#"
        public fn main(): void {
            var v: string = null;
            let a: bool = v == null;
            io::println(a ? "PASS" : "FAIL");
        }
    "#,
    )
    .expect("compat IR should succeed");
    assert!(
        ir.contains(&format!("store ptr {}, ptr %v.ptr", SENTINEL)),
        "null local must store the null sentinel, got:\n{}",
        ir
    );
    assert!(
        ir.contains("nullcmp.null.or.sentinel"),
        "`== null` must use the null comparison rule, got:\n{}",
        ir
    );
}

/// A null local is distinct from a non-empty string.
#[test]
fn null_string_local_differs_from_text() {
    let ir = compile_program_to_ir_compat(
        r#"
        public fn main(): void {
            var v: string = null;
            let b: bool = v != "x";
            io::println(b ? "PASS" : "FAIL");
        }
    "#,
    )
    .expect("compat IR should succeed");
    assert!(
        ir.contains("memcmp"),
        "null vs text must compare content, got:\n{}",
        ir
    );
}

/// An empty string keeps a real buffer (not the sentinel), so it is not null.
#[test]
fn empty_string_is_not_null() {
    let ir = compile_program_to_ir_compat(
        r#"
        public fn main(): void {
            let e: string = "";
            let c: bool = e == null;
            io::println(c ? "PASS" : "FAIL");
        }
    "#,
    )
    .expect("compat IR should succeed");
    let store = ir
        .lines()
        .find(|l| l.trim_start().starts_with("store") && l.contains("%e.ptr"))
        .expect("empty string pointer store");
    assert!(
        !store.contains(SENTINEL),
        "empty string must not store the null sentinel, got:\n{}",
        ir
    );
    assert!(
        ir.contains("nullcmp.null.or.sentinel"),
        "`== null` must use the null comparison rule, got:\n{}",
        ir
    );
}

/// A null class field is the same null value as a null local.
#[test]
fn null_field_compares_equal_to_null() {
    let ir = compile_program_to_ir_compat(
        r#"
        public class Holder {
            public string f;
            public fn init() { this.f = null; }
            public fn check(): bool { return this.f == null; }
        }
        public fn main(): void {
            let h = new Holder();
            io::println(h.check() ? "PASS" : "FAIL");
        }
    "#,
    )
    .expect("compat IR should succeed");
    let store = ir
        .lines()
        .find(|l| l.trim_start().starts_with("store") && l.contains("%f.store.gep"))
        .expect("null field store");
    assert!(
        store.contains("zeroinitializer") || store.contains(SENTINEL),
        "null field must store a null representation, got:\n{}",
        ir
    );
    assert!(
        ir.contains("nullcmp.null.or.sentinel"),
        "field `== null` must use the null comparison rule, got:\n{}",
        ir
    );
}

/// A null returned from a function compares equal to null after binding.
#[test]
fn null_return_compares_equal_to_null() {
    let ir = compile_program_to_ir_compat(
        r#"
        public fn get(): string {
            return null;
        }
        public fn main(): void {
            let r: string = get();
            let c: bool = r == null;
            io::println(c ? "PASS" : "FAIL");
        }
    "#,
    )
    .expect("compat IR should succeed");
    assert!(
        ir.contains("nullcmp.null.or.sentinel"),
        "returned null must compare equal to null, got:\n{}",
        ir
    );
}
