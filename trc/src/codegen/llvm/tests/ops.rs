use super::{compile_program_to_ir_compat, compile_to_ir};

#[test]
fn unary_not_on_string_struct_tests_truthiness() {
    // The VM accepts `!value` on any type and negates its truthiness. A
    // string lowers to `{ i64, ptr }`, so `!` must test that slot instead of
    // failing with "unary '!' requires an integer operand".
    let ir = compile_program_to_ir_compat(
        r#"
        public fn main(): void {
            let s: string = "x";
            let b: bool = !s;
            io::println(b ? "T" : "F");
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("truthy.slot"),
        "expected a struct truthiness test, got:\n{}",
        ir
    );
}

#[test]
fn unary_not_on_non_bool_int_compares_against_zero() {
    // `!n` on a non-bool integer is `n == 0`, not a bitwise complement of the
    // full-width integer (which would make `!5` truthy).
    let ir = compile_program_to_ir_compat(
        r#"
        public fn main(): void {
            let n: int = 5;
            let b: bool = !n;
            io::println(b ? "T" : "F");
        }
    "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("truthy.int"),
        "expected an integer truthiness test, got:\n{}",
        ir
    );
}

    #[test]
    fn string_equality_compares_content() {
        // Distinct buffers with identical bytes must compare equal:
        // lowering uses memcmp, never data-pointer equality.
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: bool = "x" == "x";
                io::println(a);
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("memcmp"),
            "expected memcmp call for string equality, got:\n{}",
            ir
        );
        assert!(
            !ir.contains("ptr.eq"),
            "string equality must not compare data pointers, got:\n{}",
            ir
        );
    }

    #[test]
    fn null_string_comparison_checks_the_null_sentinel() {
        // A null string is materialised as { 4, @.titrate.null.sentinel }, so
        // comparing only { 0, null } against the null literal said false
        // while the VM says true.
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let n: string = "";
                let a: bool = n == null;
                let b: bool = n != null;
                io::println(a ? "T" : "F");
                io::println(b ? "T" : "F");
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("nullcmp.null.or.sentinel"),
            "expected the null comparison to accept the sentinel pointer, got:\n{}",
            ir
        );
    }

    // ---- Operator tests (Task 1.3) ----

    #[test]
    fn int_addition() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                let b: int = 2;
                a + b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("add"), "expected add instruction, got:\n{}", ir);
    }

    #[test]
    fn int_subtraction() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 5;
                let b: int = 3;
                a - b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("sub"), "expected sub instruction, got:\n{}", ir);
    }

    #[test]
    fn int_multiplication() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 3;
                let b: int = 4;
                a * b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("mul"), "expected mul instruction, got:\n{}", ir);
    }

    #[test]
    fn int_division() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 10;
                let b: int = 2;
                a / b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("sdiv"),
            "expected sdiv instruction, got:\n{}",
            ir
        );
    }

    #[test]
    fn int_division_guards_min_by_minus_one() {
        // `INT_MIN / -1` is UB for a raw sdiv; the backend must select the
        // wrapped result instead (matching the VM).
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 10;
                let b: int = 2;
                a / b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("div.overflow") && ir.contains("div.wrapped"),
            "expected INT_MIN/-1 guard, got:\n{}",
            ir
        );
    }

    #[test]
    fn int_modulo() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 10;
                let b: int = 3;
                a % b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("srem"),
            "expected srem instruction, got:\n{}",
            ir
        );
    }

    #[test]
    fn float_addition() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: double = 1.0;
                let b: double = 2.0;
                a + b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("fadd"),
            "expected fadd instruction, got:\n{}",
            ir
        );
    }

    #[test]
    fn float_subtraction() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: double = 5.0;
                let b: double = 3.0;
                a - b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("fsub"),
            "expected fsub instruction, got:\n{}",
            ir
        );
    }

    #[test]
    fn float_multiplication() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: double = 3.0;
                let b: double = 4.0;
                a * b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("fmul"),
            "expected fmul instruction, got:\n{}",
            ir
        );
    }

    #[test]
    fn float_division() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: double = 10.0;
                let b: double = 2.0;
                a / b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("fdiv"),
            "expected fdiv instruction, got:\n{}",
            ir
        );
    }

    #[test]
    fn int_equal_comparison() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                let b: int = 2;
                a == b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("icmp eq"), "expected icmp eq, got:\n{}", ir);
    }

    #[test]
    fn int_not_equal_comparison() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                let b: int = 2;
                a != b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("icmp ne"), "expected icmp ne, got:\n{}", ir);
    }

    /// Bool and int compare numerically (`false == 0` is true), matching the
    /// VM. The bool operand is zero-extended to the int width and compared at
    /// runtime; it must never be answered statically.
    #[test]
    fn bool_int_equality_compares_at_runtime() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let b: bool = false;
                let n: int = 0;
                let eq: bool = b == n;
                let ne: bool = b != n;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("icmp eq i32") && ir.contains("icmp ne i32"),
            "bool/int comparison must be a runtime i32 compare, got:\n{}",
            ir
        );
        assert!(
            ir.contains("coerce.zext"),
            "bool operand must be zero-extended, not sign-extended, got:\n{}",
            ir
        );
    }

    #[test]
    fn int_less_than() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                let b: int = 2;
                a < b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("icmp slt"), "expected icmp slt, got:\n{}", ir);
    }

    #[test]
    fn int_greater_than() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                let b: int = 2;
                a > b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("icmp sgt"), "expected icmp sgt, got:\n{}", ir);
    }

    #[test]
    fn int_less_equal() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                let b: int = 2;
                a <= b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("icmp sle"), "expected icmp sle, got:\n{}", ir);
    }

    #[test]
    fn int_greater_equal() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                let b: int = 2;
                a >= b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("icmp sge"), "expected icmp sge, got:\n{}", ir);
    }

    #[test]
    fn logical_and_short_circuits() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: bool = true;
                let b: bool = false;
                a && b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("phi"),
            "expected phi for short-circuit &&, got:\n{}",
            ir
        );
    }

    #[test]
    fn logical_or_short_circuits() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: bool = true;
                let b: bool = false;
                a || b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("phi"),
            "expected phi for short-circuit ||, got:\n{}",
            ir
        );
    }

    #[test]
    fn logical_not() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: bool = true;
                !a;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("xor"), "expected xor for !, got:\n{}", ir);
    }

    #[test]
    fn bitwise_and() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 255;
                let b: int = 15;
                a & b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("and"), "expected and instruction, got:\n{}", ir);
    }

    #[test]
    fn bitwise_or() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 240;
                let b: int = 15;
                a | b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("or"), "expected or instruction, got:\n{}", ir);
    }

    #[test]
    fn bitwise_xor() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 255;
                let b: int = 15;
                a ^ b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("xor"), "expected xor instruction, got:\n{}", ir);
    }

    #[test]
    fn bitwise_not() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 255;
                ~a;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("xor"), "expected xor for ~, got:\n{}", ir);
    }

    #[test]
    fn bitwise_left_shift() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                let b: int = 4;
                a << b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("shl"), "expected shl instruction, got:\n{}", ir);
    }

    #[test]
    fn bitwise_right_shift() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 256;
                let b: int = 2;
                a >> b;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("ashr"),
            "expected ashr instruction, got:\n{}",
            ir
        );
    }

    #[test]
    fn unary_negation_int() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 5;
                -a;
            }
        "#,
        )
        .expect("IR should succeed");
        // -a is compiled as 0 - a
        assert!(
            ir.contains("sub"),
            "expected sub for negation, got:\n{}",
            ir
        );
    }

    #[test]
    fn unary_negation_float() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: double = 5.0;
                -a;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("fneg"),
            "expected fneg instruction, got:\n{}",
            ir
        );
    }

    // ---- Control flow tests (Task 1.4) ----

    #[test]
    fn if_statement() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                if (a > 0) {
                    io::println("positive");
                }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("if.then"),
            "expected if.then block, got:\n{}",
            ir
        );
        assert!(ir.contains("if.end"), "expected if.end block, got:\n{}", ir);
        assert!(
            ir.contains("br i1"),
            "expected conditional branch, got:\n{}",
            ir
        );
    }

    #[test]
    fn if_else_statement() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                if (a > 0) {
                    io::println("positive");
                } else {
                    io::println("non-positive");
                }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("if.then"),
            "expected if.then block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("if.else"),
            "expected if.else block, got:\n{}",
            ir
        );
        assert!(ir.contains("if.end"), "expected if.end block, got:\n{}", ir);
    }

    #[test]
    fn while_loop() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                var i: int = 0;
                while (i < 10) {
                    i = i + 1;
                }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("while.cond"),
            "expected while.cond block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("while.body"),
            "expected while.body block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("while.end"),
            "expected while.end block, got:\n{}",
            ir
        );
    }

    #[test]
    fn do_while_loop() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                var i: int = 0;
                do {
                    i = i + 1;
                } while (i < 10);
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("do.body"),
            "expected do.body block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("do.cond"),
            "expected do.cond block, got:\n{}",
            ir
        );
        assert!(ir.contains("do.end"), "expected do.end block, got:\n{}", ir);
    }

    #[test]
    fn for_in_range_loop() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                for (i in 0..10) {
                    io::println(i);
                }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("for.cond"),
            "expected for.cond block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("for.body"),
            "expected for.body block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("for.inc"),
            "expected for.inc block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("for.end"),
            "expected for.end block, got:\n{}",
            ir
        );
    }

    #[test]
    fn for_in_inclusive_range_loop() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                for (i in 0..=5) {
                    io::println(i);
                }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("for.cond"),
            "expected for.cond block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("for.body"),
            "expected for.body block, got:\n{}",
            ir
        );
    }

    #[test]
    fn c_style_for_loop() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                for (var i = 0; i < 10; i++) {
                    io::println(i);
                }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("cfor.cond"),
            "expected cfor.cond block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("cfor.body"),
            "expected cfor.body block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("cfor.inc"),
            "expected cfor.inc block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("cfor.end"),
            "expected cfor.end block, got:\n{}",
            ir
        );
    }

    #[test]
    fn switch_statement() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let x: int = 1;
                switch (x) {
                    case 0 => io::println("zero");
                    case 1 => io::println("one");
                    case _ => io::println("other");
                }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("switch"),
            "expected switch instruction, got:\n{}",
            ir
        );
        assert!(
            ir.contains("switch.end"),
            "expected switch.end block, got:\n{}",
            ir
        );
    }

    #[test]
    fn switch_on_string_compares_content() {
        // A string scrutinee has no integer tag: cases must be matched with
        // string equality (memcmp), not by casting the { i64, ptr } to an int.
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let s: string = "hello";
                switch (s) {
                    case "hi" => io::println("greeting");
                    case "hello" => io::println("salute");
                    case _ => io::println("unknown");
                }
            }
        "#,
        )
        .expect("string switch IR should succeed");
        assert!(
            ir.contains("memcmp"),
            "expected memcmp for string switch cases, got:\n{}",
            ir
        );
    }

    #[test]
    fn switch_wildcard_is_the_default_target() {
        // The VM matches cases in order, so `case _` catches every value that
        // reaches it; the LLVM switch must fall back to that block.
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let x: int = 9;
                switch (x) {
                    case 1 => io::println("one");
                    case _ => io::println("other");
                }
            }
        "#,
        )
        .expect("IR should succeed");
        let switch_line = ir
            .lines()
            .find(|l| l.trim_start().starts_with("switch i32"))
            .expect("expected a switch i32 instruction");
        assert!(
            switch_line.contains("label %switch.case"),
            "wildcard case must be the switch default, got: {}",
            switch_line
        );
        assert!(
            !switch_line.contains("label %switch.end"),
            "wildcard case must not fall through to switch.end, got: {}",
            switch_line
        );
    }

    #[test]
    fn ternary_expression() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 1;
                let b: int = a > 0 ? 1 : 0;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("tern.then"),
            "expected tern.then block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("tern.else"),
            "expected tern.else block, got:\n{}",
            ir
        );
        assert!(
            ir.contains("tern.end"),
            "expected tern.end block, got:\n{}",
            ir
        );
        assert!(ir.contains("phi"), "expected phi for ternary, got:\n{}", ir);
    }

    #[test]
    fn break_in_while_loop() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                var i: int = 0;
                while (i < 100) {
                    if (i == 5) {
                        break;
                    }
                    i = i + 1;
                }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("while.end"),
            "expected while.end block for break, got:\n{}",
            ir
        );
    }

    #[test]
    fn continue_in_while_loop() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                var i: int = 0;
                while (i < 10) {
                    i = i + 1;
                    if (i == 5) {
                        continue;
                    }
                }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("while.cond"),
            "expected while.cond block for continue, got:\n{}",
            ir
        );
    }

    #[test]
    fn nested_if_else() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let a: int = 5;
                if (a > 0) {
                    if (a > 10) {
                        io::println("big");
                    } else {
                        io::println("small");
                    }
                } else {
                    io::println("negative");
                }
            }
        "#,
        )
        .expect("IR should succeed");
        // Should have two if.then blocks (one for outer, one for inner)
        let count = ir.matches("if.then").count();
        assert!(
            count >= 2,
            "expected at least 2 if.then blocks, got {}:\n{}",
            count,
            ir
        );
    }

    /// Quads are carried as f64 (Value::Quad(f64)), matching double's LLVM
    /// type; assigning a double to a quad must not insert any conversion.
    #[test]
    fn double_assigns_to_quad_parameter() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let d: double = 1.5;
                let q: quad = d;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("alloca double") && !ir.contains("fpext"),
            "expected quad to lower as double with no extension, got:\n{}",
            ir
        );
    }

    /// `String.compareTo` has no native runtime symbol; it lowers to the
    /// memcmp-based lexicographic ordering shared with `<`/`>`.
    #[test]
    fn string_compare_to_lowers_to_memcmp() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let c: int = String.compareTo("a", "b");
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(ir.contains("memcmp"), "expected memcmp for compareTo, got:\n{}", ir);
    }

    /// A module or class receiver (`String.compareTo`) is a static-style call
    /// with a deliberately null `this`; it must not emit the null-receiver
    /// abort guard, which would terminate the program before dispatch.
    #[test]
    fn static_style_receiver_is_not_null_guarded() {
        let ir = compile_to_ir(
            r#"
            public fn main(): void {
                let c: int = String.compareTo("a", "b");
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            !ir.contains("cannot invoke"),
            "a static-style receiver must not take the null-receiver abort path, got:\n{}",
            ir
        );
    }

    /// `Result.isOk()` is a builtin method that may be used without importing
    /// `tt::lang::Result`. If its return type is unknown, the bool/int equality
    /// rule answers `isOk() == false` statically and the check silently becomes
    /// a constant.
    #[test]
    fn result_isok_comparison_is_not_constant_folded() {
        let ir = compile_to_ir(
            r#"
            public fn risky(fail: bool): Result<int, string> {
                if (fail) { return Err("boom"); }
                return Ok(7);
            }
            public fn main(): void {
                let r: Result<int, string> = Err("boom");
                if (r.isOk() == false) { io::println("err"); }
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("icmp eq i1"),
            "isOk() must be compared at runtime, not folded to a constant, got:\n{}",
            ir
        );
    }

    /// Enum equality must be lowered inline (tag + payload fields), not routed
    /// through the native bridge: the bridge marshals compiled enums as opaque
    /// object pointers, so its runtime helper can only compare addresses.
    #[test]
    fn enum_equality_lowers_inline() {        let ir = super::compile_program_to_ir(
            r#"
            enum E {
                A(string),
                B,
            }
            public fn main(): void {
                let x: E = B();
                let y: E = A("k");
                let eq: bool = x == y;
                let ne: bool = x != y;
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("enum.tags.eq"),
            "expected inline enum tag comparison, got:\n{}",
            ir
        );
        assert!(
            !ir.contains("Enum_equals"),
            "enum equality must not go through the native bridge, got:\n{}",
            ir
        );
    }

    /// A `null` literal passed to a by-reference generic/container parameter
    /// must materialize a full zeroed `{ i64, ptr }` slot. An 8-byte pointer
    /// slot leaves the callee reading its neighbour as a non-null payload.
    #[test]
    fn null_container_argument_uses_full_container_slot() {
        let ir = super::compile_program_to_ir(
            r#"
            public fn isNull<T>(obj: T): bool {
                if (obj == null) { return true; }
                return false;
            }
            public fn main(): void {
                let r: bool = isNull<ArrayList<int>>(null);
            }
        "#,
        )
        .expect("IR should succeed");
        assert!(
            ir.contains("alloca { i64, ptr }") && ir.contains("null.container.slot"),
            "expected a full container-sized null slot, got:\n{}",
            ir
        );
    }
