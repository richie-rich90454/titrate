use super::{compile_program_to_ir, compile_program_to_ir_compat};

/// Compile a program that stores `stmt` into a `HashMap<string, Variant>` and
/// checks the read-back value with `is string`, returning the IR.
fn is_string_ir(body: &str) -> String {
    let source = format!(
        r#"
        import tt::util::HashMap;
        import tt::util::ArrayList;
        import tt::lang::String;
        public fn main(): void {{
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            {}
            let v: Variant = m.get("k");
            io::println((v is string) ? "y" : "n");
        }}
        "#,
        body
    );
    compile_program_to_ir(&source).expect("compile is string")
}

/// A string Variant keeps a byte length and a data pointer; an empty string is
/// `{ 0, buf }` whose buffer starts with the NUL terminator. The check must not
/// require a non-zero length, or every empty string read back from a map is
/// reported as not-a-string.
#[test]
fn empty_string_variant_is_a_string() {
    let ir = is_string_ir(r#"m.put("k", "");"#);
    assert!(ir.contains("is.string.empty"), "{}", ir);
    assert!(ir.contains("is.string.firstbyte.zero"), "{}", ir);
    assert!(ir.contains("is.string.len.zero"), "{}", ir);
}

/// An integer Variant is `{ bits, marker }`: the numeric marker in the shape
/// word must exclude it before any dereference of the data word.
#[test]
fn integer_variant_is_not_a_string() {
    let ir = is_string_ir(r#"m.put("k", 7);"#);
    assert!(ir.contains("is.string.shaped"), "{}", ir);
    assert!(ir.contains("is.string.deref"), "{}", ir);
    assert!(ir.contains("variant.shape.ismarker"), "{}", ir);
}

/// A double Variant is `{ bits, width code }`: a small width code is not a
/// data pointer and must exclude it.
#[test]
fn double_variant_is_not_a_string() {
    let ir = is_string_ir(r#"m.put("k", 1.5);"#);
    assert!(ir.contains("is.string.nocode"), "{}", ir);
    assert!(ir.contains("variant.shape.double.code"), "{}", ir);
}

/// Casting an int Variant to `double` must convert the integer payload, not
/// reinterpret its bits as IEEE-754 (an int box carries the numeric marker,
/// so the shape says "integer"). This is what made `Series.describe` fail:
/// `max` is an int Variant and `max as double` returned a denormal.
#[test]
fn integer_variant_casts_to_double_as_a_number() {
    // Variant -> double is only allowed in --compat mode (the analyzer rejects
    // the dynamic cast otherwise), matching how the stdlib corpus runs.
    let ir = compile_program_to_ir_compat(
        r#"
        import tt::util::ArrayList;
        public fn main(): void {
            let l: ArrayList<Variant> = new ArrayList<Variant>();
            l.add(3);
            let x: Variant = l.get(0);
            let d: double = x as double;
            if (d > 0.0) { io::println("pos"); }
        }
        "#,
    )
    .expect("compile int Variant to double");
    assert!(ir.contains("cast.variant.itof"), "{}", ir);
    assert!(ir.contains("cast.variant.double.pick"), "{}", ir);
    assert!(ir.contains("cast.variant.num.pick"), "{}", ir);
}

/// A compiled closure erased into a Variant slot is `{fn_ptr, capture}`, the
/// same shape as a string or array. The marshaller must ask the runtime
/// registry for the exact pair and rebuild TV_CLOSURE instead of decoding the
/// slot as a string/container (which collapsed every closure key to one).
#[test]
fn erased_closure_variant_is_marshalled_as_closure() {
    let ir = compile_program_to_ir(
        r#"
        public fn main(): void {
            let mk = fn(x: int): fn(): int { return fn(): int { return x; }; };
            let l: ArrayList<Variant> = new ArrayList<Variant>();
            l.add(mk(1));
            l.add(mk(2));
            let c1: Variant = l.get(0);
            let c2: Variant = l.get(1);
            let m: HashMap<Variant, int> = new HashMap<Variant, int>();
            m.put(c1, 1);
            m.put(c2, 2);
            m.put("hello", 3);
            let a: ArrayList<int> = new ArrayList<int>();
            a.add(7);
            m.put(a, 4);
            m.put(5, 5);
            io::println(Integer.toString(m.size()));
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("@titrate_closure_is_registered"),
        "the runtime closure registry must be consulted:\n{}",
        ir
    );
    assert!(ir.contains("variant.is.closure"), "{}", ir);
    assert!(ir.contains("variant.nonnumeric.closure"), "{}", ir);
    assert!(
        ir.contains("variant.is.number.checked"),
        "a closure must not take the numeric path:\n{}",
        ir
    );
}

/// A container Variant is `{ len, backing }` whose first element word is a TV
/// tag. The tag bound must cover the whole tag range (up to
/// TV_COMPILED_OBJECT = 23), not stop at TV_QUAD, so a container whose first
/// element is a handle/closure/compiled object is still not a string.
#[test]
fn container_variant_is_not_a_string() {
    let ir = is_string_ir(
        r#"
        let l: ArrayList<int> = new ArrayList<int>();
        l.add(9);
        m.put("k", l);
        "#,
    );
    assert!(ir.contains("is.string.istag"), "{}", ir);
    assert!(
        ir.contains("icmp ule i32") && ir.contains(", 23"),
        "the tag bound must be the full TV tag range:\n{}",
        ir
    );
}
