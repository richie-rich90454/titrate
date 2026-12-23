//! A method that keeps its own type parameters (`map<U>`) is only valid once
//! the call site binds them. The erased specialization has no valid ABI for a
//! generic return: a closure call returns a bare scalar, which cannot satisfy
//! a `Variant` parameter. `mono.rs` therefore skips the erased copy and lets
//! `instantiate_llvm_method` compile the concrete one.

use super::*;

#[test]
fn erased_generic_method_is_not_emitted_but_call_site_specialization_is() {
    let ir = compile_program_to_ir_compat(
        r#"
        public class Box<T> {
            public T v;
            public fn init(x: T) { this.v = x; }
            public fn map<U>(f: fn(T): U): Box<U> {
                return makeBox(f(this.v));
            }
        }
        public fn makeBox<T>(x: T): Box<T> {
            let b: Box<T> = new Box<T>(x);
            return b;
        }
        public fn main(): void {
            let b: Box<int> = new Box<int>(1);
            let m: Box<int> = b.map(fn(x: int): int => x + 1);
        }
        "#,
    )
    .expect("erased generic method must not be emitted with an invalid ABI");
    assert!(
        ir.contains("@Box__int_map__int"),
        "the call-site specialization must still be emitted:\n{}",
        ir
    );
    assert!(
        !ir.contains("@Box__Variant_map("),
        "the erased method body must be skipped:\n{}",
        ir
    );
}
