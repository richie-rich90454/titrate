use super::compile_program_to_ir_compat;

/// A char literal passed to a `string` parameter must be materialised as a
/// one-character string (`String.fromCharCode`), not boxed as a numeric
/// Variant: the callee then sees the character, not a code point in a
/// `{ i64, ptr }` slot.
#[test]
fn char_literal_to_string_param_uses_from_char_code() {
    let ir = compile_program_to_ir_compat(
        r#"
        fn take(s: string, ch: string): string { return ch; }
        public fn main(): void {
            let r: string = take("a;b", ';');
        }
    "#,
    )
    .expect("char literal must coerce to a string parameter");
    assert!(
        ir.contains("String_fromCharCode"),
        "char literal to string param must build the character, got:\n{}",
        ir
    );
}

/// The same coercion must apply to a char-typed variable, where the value is
/// loaded from a slot instead of being a constant.
#[test]
fn char_variable_to_string_param_uses_from_char_code() {
    let ir = compile_program_to_ir_compat(
        r#"
        fn take(s: string, ch: string): string { return ch; }
        public fn main(): void {
            let c: char = ';';
            let r: string = take("a;b", c);
        }
    "#,
    )
    .expect("char variable must coerce to a string parameter");
    assert!(
        ir.contains("String_fromCharCode"),
        "char variable to string param must build the character, got:\n{}",
        ir
    );
}

/// `indexOfChar(s: string, ch: string)` called with a char argument is the
/// shape that used to fail with "bad call: arg 1 expected { i64, ptr }, got
/// i32" (a scalar overload was selected while the callee takes a string).
#[test]
fn char_to_index_of_char_uses_from_char_code() {
    let ir = compile_program_to_ir_compat(
        r#"
        fn indexOfChar(s: string, ch: string): int {
            var i: int = 0;
            while (i < s.size()) {
                if (s.charAt(i) == ch) { return i; }
                i = i + 1;
            }
            return -1;
        }
        public fn main(): void {
            let p: int = indexOfChar("a:b", ':');
        }
    "#,
    )
    .expect("char argument to indexOfChar must compile");
    assert!(
        ir.contains("String_fromCharCode"),
        "indexOfChar's string parameter must receive a character, got:\n{}",
        ir
    );
}
