use super::compile_program_to_ir;

/// A closure literal passed to a generic function carries its real signature,
/// so the call's declared return type is inferred. Losing it made the result
/// "unknown" and later member calls fell back to name-only dispatch.
#[test]
fn closure_literal_arg_keeps_generic_return_type() {
    let ir = compile_program_to_ir(
        r#"
        class Holder<T> {
            public T v;
            public fn init(x: T) { this.v = x; }
            public fn peek(): T { return this.v; }
        }
        fn make<T>(f: fn(): T): Holder<T> {
            return new Holder<T>(f());
        }
        public fn main(): void {
            let h = make(fn(): int { return 7; });
            io::println(Integer.toString(h.peek()));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("Holder__int_peek"),
        "generic return type must be inferred from the closure argument:\n{}",
        ir
    );
}

/// `ArrayList.iterator()` is declared to return the `Iterator` interface, so it
/// must hand back a real `{ object, vtable }` fat pointer. A raw object pointer
/// later loses its type arguments when wrapped, producing a null vtable.
#[test]
fn arraylist_iterator_returns_interface_fat_pointer() {
    let ir = compile_program_to_ir(
        r#"
        interface Iterator<T> {
            fn next(): T;
            fn hasNext(): bool;
        }
        class ArrayListIterator<T> implements Iterator<T> {
            private ArrayList<T> inner;
            private int idx;
            public fn init(a: ArrayList<T>) { this.inner = a; this.idx = 0; }
            public fn next(): T {
                let v: T = this.inner.get(this.idx);
                this.idx = this.idx + 1;
                return v;
            }
            public fn hasNext(): bool { return this.idx < this.inner.size(); }
        }
        fn consume(it: Iterator<int>): int { return it.next(); }
        public fn main(): void {
            let items: ArrayList<int> = new ArrayList<int>();
            items.add(1);
            let x: int = consume(items.iterator());
            io::println(Integer.toString(x));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("_ivtable_Iterator_ArrayListIterator"),
        "iterator() must return an interface fat pointer with a real vtable:\n{}",
        ir
    );
    assert!(
        !ir.contains("consume({ ptr, ptr } zeroinitializer)"),
        "interface argument must not be a null fat pointer:\n{}",
        ir
    );
}
