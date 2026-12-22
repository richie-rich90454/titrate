use super::compile_program_to_ir;

/// A numeric Variant read from a map keeps its float identity: the shape word
/// carries the width code the runtime decodes, instead of a raw null word.
#[test]
fn map_get_double_tags_its_shape_word_with_the_width_code() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("d", 1.5);
            let v: Variant = m.get("d");
            io::println(v.toString());
        }
        "#,
    )
    .expect("compile map get");
    assert!(ir.contains("numshape.double.code"), "{}", ir);
    assert!(ir.contains("map.get.variant.tagged"), "{}", ir);
}

/// Bool and string Variants must keep enough shape information to survive a
/// native round trip: a bool is not an int, and a string is not a container.
#[test]
fn bool_and_string_variants_keep_their_identity_across_native_calls() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("b", true);
            m.put("s", "hi");
            let b: Variant = m.get("b");
            let s: Variant = m.get("s");
            io::println(((b is bool) ? "y" : "n") + ((s is string) ? "y" : "n"));
        }
        "#,
    )
    .expect("compile bool and string variants");
    assert!(ir.contains("numshape.bool.code"), "{}", ir);
    assert!(ir.contains("is.bool.code"), "{}", ir);
    assert!(ir.contains("is.string"), "{}", ir);
}

/// A Variant holding a boxed float must be classified as a number when it is
/// marshalled into a native call: the width code in its shape word is not a
/// data pointer and must never be dereferenced.
#[test]
fn native_variant_arg_treats_a_width_code_as_numeric() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("d", 1.5);
            let v: Variant = m.get("d");
            m.put("copy", v);
        }
        "#,
    )
    .expect("compile native variant arg");
    assert!(ir.contains("variant.is.floatbox"), "{}", ir);
    assert!(ir.contains("variant.numeric"), "{}", ir);
}

/// An integer Variant keeps the shared numeric marker, which both `int` and
/// `long` reads understand.
#[test]
fn map_get_int_keeps_the_numeric_marker() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("i", 7);
            let v: Variant = m.get("i");
            io::println(v.toString());
        }
        "#,
    )
    .expect("compile map get int");
    assert!(ir.contains("numshape.int.code"), "{}", ir);
    assert!(ir.contains(".titrate.numeric.box"), "{}", ir);
}

/// `is double` on a Variant must read the width code rather than the static
/// (Variant) type, or JsonValue.fromNative rejects every boxed number.
#[test]
fn is_double_reads_the_shape_width_code() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("d", 1.5);
            let v: Variant = m.get("d");
            io::println((v is double) ? "y" : "n");
        }
        "#,
    )
    .expect("compile is double");
    assert!(ir.contains("is.num.code"), "{}", ir);
}

/// `is Variant` must not treat a boxed float's width code as an object word
/// and load a vtable through it.
#[test]
fn is_variant_rejects_a_width_code_before_the_vtable_load() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("d", 1.5);
            let v: Variant = m.get("d");
            io::println((v is Variant) ? "y" : "n");
        }
        "#,
    )
    .expect("compile is Variant");
    assert!(ir.contains("is.variant.nocode"), "{}", ir);
}

/// The container check shares the shape word: a width code is never a
/// backing-store pointer to dereference.
#[test]
fn container_is_skips_a_numeric_shape_word() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("d", 1.5);
            let v: Variant = m.get("d");
            io::println((v is ArrayList) ? "y" : "n");
        }
        "#,
    )
    .expect("compile is ArrayList");
    assert!(ir.contains("is.container.notnumeric"), "{}", ir);
}

/// toString must render a width-coded box through the numeric path instead of
/// handing the shape word to the string concatenation.
#[test]
fn variant_tostring_renders_a_width_coded_box_as_a_number() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("d", 1.5);
            let v: Variant = m.get("d");
            io::println(v.toString());
        }
        "#,
    )
    .expect("compile toString");
    assert!(ir.contains("boxed.is.double"), "{}", ir);
    assert!(ir.contains("boxed.pick.double"), "{}", ir);
}

/// The typed accessor must classify the shape word as numeric before it can
/// dereference word 1 as a vtable.
#[test]
fn variant_accessor_classifies_the_shape_word_as_numeric() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::HashMap;
        public fn main(): void {
            let m: HashMap<string, Variant> = new HashMap<string, Variant>();
            m.put("d", 1.5);
            let v: Variant = m.get("d");
            let d: double = v.asDouble();
        }
        "#,
    )
    .expect("compile asDouble");
    assert!(ir.contains("variant.num.width"), "{}", ir);
}
