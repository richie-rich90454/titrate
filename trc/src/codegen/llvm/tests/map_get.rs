use super::compile_to_ir;

/// The missing-key sentinel for an int map must be the i32 signed minimum,
/// the value binary.rs's `null.cmp` treats as null, so `get(missing) == null`
/// holds like on the VM.
#[test]
fn map_get_int_missing_key_uses_i32_null_sentinel() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            var m = new HashMap<string, int>();
            m.put("k", 7);
            let v: int = m.get("k");
            io::println(Integer.toString(v));
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(ir.contains("map.get.isnull"), "no missing-key test:\n{}", ir);
    assert!(
        ir.contains("i32 -2147483648"),
        "int sentinel must be i32::MIN:\n{}",
        ir
    );
}

/// A long map compiled the i32 sentinel sign-extended into i64
/// (-2147483648), which `null.cmp` (i64::MIN) never matches. The sentinel
/// must be the i64 signed minimum.
#[test]
fn map_get_long_missing_key_uses_i64_null_sentinel() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            var m = new HashMap<string, long>();
            m.put("k", 7L);
            let v: long = m.get("k");
            io::println(Integer.toString(v));
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(ir.contains("map.get.isnull"), "no missing-key test:\n{}", ir);
    assert!(
        ir.contains("i64 -9223372036854775808"),
        "long sentinel must be i64::MIN:\n{}",
        ir
    );
}

/// A missing string value must stay null: the payload is routed through the
/// null-aware string rendering so it prints "null" and still compares equal
/// to null, while a present string keeps its length and buffer.
#[test]
fn map_get_string_missing_key_is_null_aware() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            var m = new HashMap<string, string>();
            m.put("k", "v");
            let v: string = m.get("k");
            io::println(v);
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("map.get.string.out.ptr"),
        "string payload must be rebuilt after null-aware rendering:\n{}",
        ir
    );
    assert!(
        ir.contains("null.is"),
        "missing string must go through null_aware_string:\n{}",
        ir
    );
}
