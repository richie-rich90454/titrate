//! Variant argument shaping: a value crossing into a `Variant` parameter must
//! stay self-describing (object pointer or numeric marker), never collapse to
//! the null shape `{ 0, null }`.

use super::*;

/// An int zero passed to a Variant parameter is a number, not null. The cast
/// leaves `{ 0, null }`, so the call site must attach the numeric marker.
#[test]
fn int_zero_variant_arg_gets_numeric_marker() {
    let ir = compile_program_to_ir(
        r#"
        import tt::lang::Variant;
        public fn take(v: Variant): bool { return v == null; }
        public fn main(): void {
            let z: int = 0;
            io::println("" + take(z));
        }
        "#,
    )
    .expect("compile zero variant arg");
    assert!(ir.contains("variant.arg.marked"), "{}", ir);
}

/// A class instance passed to a Variant parameter is boxed as `{ 0, object }`
/// instead of failing the pointer -> struct coercion.
#[test]
fn class_instance_variant_arg_is_boxed_as_object() {
    let ir = compile_program_to_ir(
        r#"
        import tt::lang::Variant;
        class Holder { public int x; public fn init() { this.x = 1; } }
        public fn take(v: Variant): bool { return v == null; }
        public fn main(): void {
            let h: Holder = new Holder();
            io::println("" + take(h));
        }
        "#,
    )
    .expect("compile object variant arg");
    assert!(ir.contains("variant.arg.obj"), "{}", ir);
}

/// Storing `0 as Variant` in a Variant slot keeps the numeric tag: the read
/// side then re-marks it, so the element is not null.
#[test]
fn numeric_cast_variant_slot_is_tagged_int_not_null() {
    let ir = compile_program_to_ir_compat(
        r#"
        import tt::lang::Variant;
        public fn main(): void {
            let l: ArrayList<Variant> = new ArrayList<Variant>();
            l.add(0 as Variant);
            let v: Variant = l.get(0);
            io::println((v == null) ? "n" : "y");
        }
        "#,
    )
    .expect("compile variant slot");
    assert!(ir.contains("store i32 5, ptr %slot.elem"), "{}", ir);
    assert!(!ir.contains("slot.tag.null.select"), "{}", ir);
}

/// A constructor call whose parameter is Variant boxes the class instance as
/// `{ 0, object }` (build_this_call_args), instead of failing the pointer ->
/// struct coercion.
#[test]
fn this_call_variant_arg_boxes_class_instance() {
    let ir = compile_program_to_ir(
        r#"
        import tt::lang::Variant;
        class Holder {
            public Variant stored;
            public fn init(v: Variant) { this.stored = v; }
        }
        public fn main(): void {
            let a: Holder = new Holder(1);
            let b: Holder = new Holder(a);
            io::println(Boolean.toString(b.stored == null));
        }
        "#,
    )
    .expect("compile this-call object variant arg");
    assert!(ir.contains("variant.arg.obj"), "{}", ir);
}

/// A constructor Variant parameter receiving a numeric zero keeps the numeric
/// marker, so the callee does not read it as null.
#[test]
fn this_call_variant_arg_marks_numeric_zero() {
    let ir = compile_program_to_ir(
        r#"
        import tt::lang::Variant;
        class Holder {
            public Variant stored;
            public fn init(v: Variant) { this.stored = v; }
        }
        public fn main(): void {
            let h: Holder = new Holder(0);
            io::println(Boolean.toString(h.stored == null));
        }
        "#,
    )
    .expect("compile this-call numeric variant arg");
    assert!(ir.contains(".titrate.numeric.box"), "{}", ir);
}

/// A method taking Variant accepts a string argument unchanged (the string
/// struct is already a self-describing Variant payload).
#[test]
fn method_variant_arg_accepts_string() {
    let ir = compile_program_to_ir(
        r#"
        import tt::lang::Variant;
        class Holder {
            public fn take(v: Variant): bool { return v == null; }
        }
        public fn main(): void {
            let h: Holder = new Holder();
            io::println(Boolean.toString(h.take("hello")));
        }
        "#,
    )
    .expect("compile string variant arg");
    assert!(ir.contains("Holder_take"), "{}", ir);
}

/// Optional.equals(Variant) receives another Optional: the fallback of the
/// generic runtime dispatch must shape it as a Variant object payload instead
/// of coercing a raw pointer into `{ i64, ptr }`. Mirrors tt::lang::Optional
/// because the unit harness compiles only the given source.
#[test]
fn optional_equals_optional_variant_arg_compiles() {
    let ir = compile_program_to_ir(
        r#"
        class Opt<T> {
            private T val;
            private bool present;
            public fn init(v: T, p: bool) { this.val = v; this.present = p; }
            public fn equals(other: Variant): bool {
                if (other == null) { return false; }
                if (!(other is Opt)) { return false; }
                return this.present;
            }
        }
        public fn main(): void {
            let a: Opt<int> = new Opt<int>(1, true);
            let b: Opt<int> = new Opt<int>(1, true);
            io::println(Boolean.toString(a.equals(b)));
        }
        "#,
    )
    .expect("compile optional equals optional");
    assert!(ir.contains("Opt__int_equals"), "{}", ir);
}

/// Optional.equals(Variant) receives a plain int: the numeric payload keeps
/// its marker rather than collapsing to the null shape.
#[test]
fn optional_equals_int_variant_arg_compiles() {
    let ir = compile_program_to_ir(
        r#"
        class Opt<T> {
            private T val;
            private bool present;
            public fn init(v: T, p: bool) { this.val = v; this.present = p; }
            public fn equals(other: Variant): bool {
                if (other == null) { return false; }
                return false;
            }
        }
        public fn main(): void {
            let a: Opt<int> = new Opt<int>(1, true);
            io::println(Boolean.toString(a.equals(1)));
        }
        "#,
    )
    .expect("compile optional equals int");
    assert!(ir.contains("Opt__int_equals"), "{}", ir);
}

/// A generic class method taking Variant + int keeps both shapes on the
/// runtime-dispatch fallback: the Variant is self-describing, the int is not
/// widened or narrowed.
#[test]
fn generic_method_variant_and_int_args_compile() {
    let ir = compile_program_to_ir(
        r#"
        import tt::lang::Variant;
        class Box<T> {
            public T value;
            public fn init(v: T) { this.value = v; }
            public fn mix(v: Variant, n: int): bool { return v == null || n == 0; }
        }
        public fn main(): void {
            let b: Box<int> = new Box<int>(1);
            io::println(Boolean.toString(b.mix(b, 5)));
        }
        "#,
    )
    .expect("compile generic method variant + int");
    assert!(ir.contains("Box__int_mix"), "{}", ir);
}

/// ArrayList.add(Variant) accepts a class instance and a numeric zero: the
/// element slot is a Variant, so both must stay self-describing rather than
/// collapse to null or fail the pointer coercion.
#[test]
fn arraylist_add_variant_accepts_object_and_zero() {
    let ir = compile_program_to_ir(
        r#"
        import tt::lang::Variant;
        class Holder { public int x; public fn init() { this.x = 1; } }
        public fn main(): void {
            let l: ArrayList<Variant> = new ArrayList<Variant>();
            let h: Holder = new Holder();
            l.add(h);
            l.add(0);
            io::println(Integer.toString(l.size()));
        }
        "#,
    )
    .expect("compile arraylist variant adds");
    assert!(ir.contains("slot.add.alloc"), "{}", ir);
}

/// A bool literal passed to a `Variant` parameter must be boxed with the bool
/// shape code, not left as a bare i1 (which fails the callee's `{ i64, ptr }`
/// signature and emits a typed default).
#[test]
fn bool_literal_variant_arg_is_boxed_with_bool_code() {
    let ir = compile_program_to_ir(
        r#"
        import tt::lang::Variant;
        public fn take(v: Variant): bool { return v is bool; }
        public fn main(): void {
            io::println(Boolean.toString(take(true)));
            io::println(Boolean.toString(take(false)));
        }
        "#,
    )
    .expect("compile bool variant arg");
    // The bool box keeps the 0/1 payload and the bool shape code (5).
    assert!(ir.contains("inttoptr (i64 5 to ptr)"), "{}", ir);
    assert!(ir.contains("@take({ i64, ptr }"), "{}", ir);
}

/// A `Variant` read from a map through `values()` keeps a bool element's
/// identity: the TV_BOOL payload is re-tagged with the bool shape code so it
/// renders as `true`/`false` instead of the int `1` (and `false` as null).
#[test]
fn bool_variant_from_map_values_keeps_bool_shape() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        import tt::util::ArrayList;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("a", true);
            let vals: ArrayList<Variant> = m.values();
            let v: Variant = vals.get(0);
            io::println(toString(v));
        }
        "#,
    )
    .expect("compile map values bool variant");
    assert!(ir.contains("vararr.bool"), "{}", ir);
    assert!(ir.contains("vararr.tagged.bool"), "{}", ir);
}

/// A bool stored in `ArrayList<Variant>` and read back stays a bool, not an
/// int: the element slot carries TV_BOOL and the read side re-tags its shape.
#[test]
fn bool_variant_from_list_keeps_bool_shape() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::ArrayList;
        public fn main(): void {
            let l: ArrayList<Variant> = new ArrayList<Variant>();
            l.add(true);
            l.add(false);
            let v: Variant = l.get(0);
            io::println(toString(v));
        }
        "#,
    )
    .expect("compile list bool variant");
    assert!(ir.contains("vararr.tagged.bool"), "{}", ir);
}

/// A direct `bool as Variant` cast keeps the bool shape code in the box's
/// second word, so a later `is bool` / toString renders true instead of 1.
#[test]
fn direct_bool_to_variant_cast_keeps_bool_shape() {
    let ir = compile_program_to_ir_compat(
        r#"
        import tt::lang::Variant;
        public fn main(): void {
            let v: Variant = true as Variant;
            io::println(toString(v));
        }
        "#,
    )
    .expect("compile bool to variant cast");
    assert!(ir.contains("inttoptr (i64 5 to ptr)"), "{}", ir);
}
