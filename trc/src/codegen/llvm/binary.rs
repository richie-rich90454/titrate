// Binary operator lowering

use super::types as llvm_types;
use super::{native_bridge, LlvmBackend};
use crate::ast::{Expr, Operator, Type};
use inkwell::values::BasicValueEnum;

impl<'ctx> LlvmBackend<'ctx> {
    /// Operators that lower to integer/float arithmetic or bitwise IR. Pointer
    /// and struct operands are never valid here, even if both sides agree.
    fn is_numeric_arithmetic(op: &Operator) -> bool {
        matches!(
            op,
            Operator::Add
                | Operator::Sub
                | Operator::Mul
                | Operator::Div
                | Operator::Mod
                | Operator::BitAnd
                | Operator::BitOr
                | Operator::BitXor
                | Operator::BitShl
                | Operator::BitShr
                | Operator::BitUshr
        )
    }

    /// Reject operand-category and width mismatches before calling the
    /// panicking `into_int_value` / `into_float_value` accessors or building
    /// IR instructions that would trip an LLVM assertion. Includes source-level
    /// types and the enclosing function so the failure is diagnosable.
    fn check_operand_categories(
        &self,
        op: &Operator,
        left_ty: &Type,
        right_ty: &Type,
        lv: BasicValueEnum<'ctx>,
        rv: BasicValueEnum<'ctx>,
    ) -> Result<(), String> {
        let func = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .and_then(|f| f.get_name().to_str().ok().map(|s| s.to_string()))
            .unwrap_or_else(|| "?".into());
        let lt = lv.get_type().print_to_string().to_string();
        let rt = rv.get_type().print_to_string().to_string();
        let expected = if lv.is_float_value() && !rv.is_float_value() {
            Some("floats")
        } else if lv.is_int_value() && !rv.is_int_value() {
            Some("integers")
        } else {
            None
        };
        if let Some(expected) = expected {
            return Err(format!(
                "codegen: binary op {:?} needs both operands to be {}, got source types {:?} and {:?} (LLVM {} and {}) in function {}",
                op, expected, left_ty, right_ty, lt, rt, func
            ));
        }
        if Self::is_numeric_arithmetic(op) {
            if !(lv.is_int_value() && rv.is_int_value())
                && !(lv.is_float_value() && rv.is_float_value())
            {
                return Err(format!(
                    "codegen: binary op {:?} requires numeric operands, got source types {:?} and {:?} (LLVM {} and {}) in function {}",
                    op, left_ty, right_ty, lt, rt, func
                ));
            }
            if lv.is_int_value() {
                let lw = lv.into_int_value().get_type().get_bit_width();
                let rw = rv.into_int_value().get_type().get_bit_width();
                if lw != rw {
                    return Err(format!(
                        "codegen: binary op {:?} requires integer operands of equal width, got {} and {} bits (source {:?}, {:?}) in function {}",
                        op, lw, rw, left_ty, right_ty, func
                    ));
                }
            } else if lv.into_float_value().get_type() != rv.into_float_value().get_type() {
                return Err(format!(
                    "codegen: binary op {:?} requires matching float types, got LLVM {} and {} in function {}",
                    op, lt, rt, func
                ));
            }
        }
        Ok(())
    }

    /// Compile a binary expression.
    pub(super) fn compile_binary(
        &mut self,
        left: &Expr,
        op: &Operator,
        right: &Expr,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        // Short-circuit logical operators.
        match op {
            Operator::And => return self.compile_short_circuit(left, right, false),
            Operator::Or => return self.compile_short_circuit(left, right, true),
            _ => {}
        }

        // String concatenation.
        let left_ty = self.infer_expr_type(left);
        let right_ty = self.infer_expr_type(right);
        // The VM's values are tagged, so a Bool never equals an Int
        // (`true != 1`, `false != 0`). Native compares them numerically;
        // answer statically instead.
        if matches!(op, Operator::Eq | Operator::Ne) {
            let is_bool = |t: &Type| t.name() == "bool";
            let is_int = |t: &Type| llvm_types::INTEGER_TYPES.contains(&t.name());
            if (is_bool(&left_ty) && is_int(&right_ty))
                || (is_int(&left_ty) && is_bool(&right_ty))
            {
                let result = matches!(op, Operator::Ne);
                return Ok(self
                    .context
                    .bool_type()
                    .const_int(result as u64, false)
                    .into());
            }
        }
        // Char literal vs string: the VM compares the char's one-character
        // string form against the string (`"a" == 'a'` is true), while the raw
        // lowering compared the string's length field to the code point. Widen
        // the literal so both sides go through the memcmp path.
        if matches!(op, Operator::Eq | Operator::Ne) {
            let char_text = |e: &Expr| match e {
                Expr::Literal(crate::ast::Literal::Char(c), _) => Some(c.to_string()),
                _ => None,
            };
            if let Some(text) = char_text(left) {
                if llvm_types::is_string(&right_ty) {
                    let sv = self.make_string_global(&text);
                    let lv = self.string_value_to_basic(sv)?;
                    let rv = self.compile_expr(right)?;
                    if let Some(v) = self.compile_binary_str_cmp(op, lv, rv, true)? {
                        return Ok(v);
                    }
                }
            }
            if let Some(text) = char_text(right) {
                if llvm_types::is_string(&left_ty) {
                    let lv = self.compile_expr(left)?;
                    let sv = self.make_string_global(&text);
                    let rv = self.string_value_to_basic(sv)?;
                    if let Some(v) = self.compile_binary_str_cmp(op, lv, rv, true)? {
                        return Ok(v);
                    }
                }
            }
        }
        if *op == Operator::Add
            && (llvm_types::is_string(&left_ty) || llvm_types::is_string(&right_ty))
        {
            let l = self.compile_string_expr(left)?;
            let r = self.compile_string_expr(right)?;
            let sv = self.build_string_concat(l, r)?;
            return self.string_value_to_basic(sv);
        }

        // Class operator overloading: `a + b` dispatches to `A.operator+`.
        // A `null` literal never dispatches: the VM resolves operators on the
        // runtime receiver, and null has none, so `x == null` is a plain null
        // check (an overload that tests `other == null` would otherwise recurse).
        let is_null_literal =
            |e: &Expr| matches!(e, Expr::Literal(crate::ast::Literal::Null, _));
        let class_name = left_ty.name();
        if !is_null_literal(left)
            && !is_null_literal(right)
            && (self.class_infos.contains_key(class_name)
                || self.class_decls.contains_key(class_name))
        {
            let sym = match op {
                Operator::Add => "+",
                Operator::Sub => "-",
                Operator::Mul => "*",
                Operator::Div => "/",
                Operator::Mod => "%",
                Operator::Eq => "==",
                Operator::Ne => "!=",
                Operator::Lt => "<",
                Operator::Gt => ">",
                Operator::Le => "<=",
                Operator::Ge => ">=",
                Operator::BitAnd => "&",
                Operator::BitOr => "|",
                Operator::BitXor => "^",
                Operator::BitShl => "<<",
                Operator::BitShr | Operator::BitUshr => ">>",
                Operator::And | Operator::Or => "",
            };
            if !sym.is_empty() {
                let method = format!("operator{}", sym);
                let declares_op = self
                    .class_decls
                    .get(class_name)
                    .map(|cd| {
                        cd.members.iter().any(|m| match m {
                            crate::ast::ClassMember::Method(mm) => mm.name == method,
                            crate::ast::ClassMember::Constructor(_) => false,
                            crate::ast::ClassMember::Field(_) => false,
                        })
                    })
                    .unwrap_or(false)
                    || self
                        .class_infos
                        .get(class_name)
                        .map(|ci| ci.method_names.iter().any(|m| m == &method))
                        .unwrap_or(false);
                if declares_op {
                    let synthetic = Expr::MemberAccess(
                        Box::new(left.clone()),
                        method,
                        crate::ast::Span::unknown(),
                    );
                    if let Some(v) =
                        self.compile_call_member(&synthetic, std::slice::from_ref(right))?
                    {
                        return Ok(v);
                    }
                }
            }
        }

        // String comparison: ==, !=, <, >, <=, >=
        // Also handle cases where the Titrate type is "unknown" but the LLVM value is a string struct.
        let lv = self.compile_expr(left)?;
        let rv = self.compile_expr(right)?;

        // A null literal compared with a string-like value checks the null
        // sentinel. The VM compares tagged values, so a null stored in a
        // string slot equals null; comparing text via memcmp would say false.
        if matches!(op, Operator::Eq | Operator::Ne) {
            let is_null_lit =
                |e: &Expr| matches!(e, Expr::Literal(crate::ast::Literal::Null, _));
            let other = if is_null_lit(left) {
                Some(rv)
            } else if is_null_lit(right) {
                Some(lv)
            } else {
                None
            };
            if let Some(other) = other {
                if let BasicValueEnum::StructValue(sv) = other {
                    if self.is_string_struct(&other) {
                        let len = self
                            .builder
                            .build_extract_value(sv, 0, "nullcmp.len")
                            .map_err(|e| format!("nullcmp len failed: {:?}", e))?
                            .into_int_value();
                        // Use the length's own type: generic boxes are
                        // { i32 tag, ptr payload }, not { i64, ptr } strings.
                        let zero = len.get_type().const_zero();
                        let ptr = self
                            .builder
                            .build_extract_value(sv, 1, "nullcmp.ptr")
                            .map_err(|e| format!("nullcmp ptr failed: {:?}", e))?
                            .into_pointer_value();
                        let zero_len = self
                            .builder
                            .build_int_compare(inkwell::IntPredicate::EQ, len, zero, "nullcmp.zero.len")
                            .map_err(|e| format!("nullcmp len compare failed: {:?}", e))?;
                        let null_ptr = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                ptr,
                                ptr.get_type().const_null(),
                                "nullcmp.null.ptr",
                            )
                            .map_err(|e| format!("nullcmp ptr compare failed: {:?}", e))?;
                        let empty_null = self
                            .builder
                            .build_and(zero_len, null_ptr, "nullcmp.is.null")
                            .map_err(|e| format!("nullcmp and failed: {:?}", e))?;
                        // A null string is also materialised as { 4, sentinel }
                        // by `null_aware_string`, so the sentinel pointer alone
                        // means null (an empty string keeps a real buffer).
                        let sentinel = self.is_null_string_sentinel(ptr)?;
                        let is_null = self
                            .builder
                            .build_or(empty_null, sentinel, "nullcmp.null.or.sentinel")
                            .map_err(|e| format!("nullcmp or failed: {:?}", e))?;
                        let result = if *op == Operator::Eq {
                            is_null
                        } else {
                            self.builder
                                .build_not(is_null, "nullcmp.not")
                                .map_err(|e| format!("nullcmp not failed: {:?}", e))?
                        };
                        return Ok(result.into());
                    }
                }
            }
        }

        // Fallback string concatenation: either compiled operand is a string
        // struct but type inference didn't detect it (e.g. user-defined
        // function calls returning "unknown"). The non-string side is coerced
        // to its string form by `coerce_to_string_value`.
        if *op == Operator::Add
            && ((lv.is_struct_value() && self.is_string_struct(&lv))
                || (rv.is_struct_value() && self.is_string_struct(&rv)))
        {
            let l = self.coerce_to_string_value(lv)?;
            let r = self.coerce_to_string_value(rv)?;
            let sv = self.build_string_concat(l, r)?;
            return self.string_value_to_basic(sv);
        }
        let is_comparison = matches!(
            op,
            Operator::Eq | Operator::Ne | Operator::Lt | Operator::Gt | Operator::Le | Operator::Ge
        );
        let left_is_str =
            llvm_types::is_string(&left_ty) || (lv.is_struct_value() && self.is_string_struct(&lv));
        let right_is_str = rv.is_struct_value() && self.is_string_struct(&rv);
        let is_str_cmp = is_comparison && (left_is_str || right_is_str);
        if let Some(v) = self.compile_binary_str_cmp(op, lv, rv, is_str_cmp)? {
            return Ok(v);
        }

        // lv and rv are already compiled above (lines 855-856).
        // Do NOT re-compile here — that creates duplicate LLVM instructions
        // and can produce different types on the second pass.

        // Extract numeric values from {i64, ptr} structs for non-string operations.
        // When ArrayList_get/HashMap_get goes through the native bridge, it returns
        // a string struct {i64, ptr} even for non-string element types. The actual
        // numeric value is packed in the i64 field (field 0).
        let (lv, rv) = if (lv.is_struct_value() || rv.is_struct_value()) && !is_str_cmp {
            let extract = |v: BasicValueEnum<'ctx>| -> Result<BasicValueEnum<'ctx>, String> {
                if let BasicValueEnum::StructValue(sv) = v {
                    if sv.get_type().count_fields() == 2 {
                        if let Ok(f0) = self.builder.build_extract_value(sv, 0, "sv.0") {
                            return Ok(f0);
                        }
                    }
                }
                Ok(v)
            };
            (extract(lv)?, extract(rv)?)
        } else {
            (lv, rv)
        };

        if let Some(v) = self.compile_binary_struct_cmp(op, lv, rv, is_comparison)? {
            return Ok(v);
        }

        // A generic null return is lowered to integer zero (e.g. Result.unwrap()
        // on Err), while the `null` literal is a pointer. Compare the integer
        // to zero instead of mixing an i32 tag with a ptr operand.
        if matches!(op, Operator::Eq | Operator::Ne) {
            let mixed = if lv.is_int_value() && rv.is_pointer_value() {
                Some((lv.into_int_value(), rv.into_pointer_value()))
            } else if lv.is_pointer_value() && rv.is_int_value() {
                Some((rv.into_int_value(), lv.into_pointer_value()))
            } else {
                None
            };
            if let Some((int_val, ptr_val)) = mixed {
                if ptr_val.is_null() {
                    let pred = match op {
                        Operator::Eq => inkwell::IntPredicate::EQ,
                        _ => inkwell::IntPredicate::NE,
                    };
                    // Unmarshalled nulls become the signed minimum sentinel
                    // (see native_bridge::unmarshal_from_titrate_declared), so a
                    // concrete integer 0 is not null, matching the VM where an
                    // Int is never equal to Null. i1 has no spare sentinel.
                    let width = int_val.get_type().get_bit_width();
                    let cmp_val = if width > 1 {
                        // Minimum signed value of this width, sign-extended.
                        // Truncate before const_int: inkwell 0.11 asserts that
                        // the value fits the type instead of silently cutting it.
                        let raw = (i64::MIN >> (64 - width)) as u64;
                        let masked = if width >= 64 {
                            raw
                        } else {
                            raw & ((1u64 << width) - 1)
                        };
                        int_val.get_type().const_int(masked, false)
                    } else {
                        int_val.get_type().const_zero()
                    };
                    return Ok(self
                        .builder
                        .build_int_compare(pred, int_val, cmp_val, "null.cmp")
                        .map_err(|e| format!("icmp null failed: {:?}", e))?
                        .into());
                }
            }
        }

        // Coerce operands to the same type if they differ (e.g., i32 var + i64 literal).
        let (lv, rv) = self.coerce_binary_operands(lv, rv)?;

        // Guard before the panicking into_*_value accessors below.
        self.check_operand_categories(op, &left_ty, &right_ty, lv, rv)?;

        // Determine if this is an integer or float operation.
        let is_float = lv.is_float_value();
        let is_int = lv.is_int_value();

        if is_float {
            let l = lv.into_float_value();
            let r = rv.into_float_value();
            // Float comparisons produce i1, not float — handle them here
            // before dispatching to compile_float_binary (which only does
            // arithmetic and would otherwise return a FloatValue).
            if let Some(pred) = Self::float_compare_predicate(op) {
                let cmp = self
                    .builder
                    .build_float_compare(pred, l, r, "fcmp")
                    .map_err(|e| format!("build_float_compare failed: {:?}", e))?;
                return Ok(cmp.into());
            }
            return Ok(self.compile_float_binary(op, l, r)?.into());
        }

        if is_int {
            let l = lv.into_int_value();
            let r = rv.into_int_value();
            return Ok(self.compile_int_binary(op, l, r, &left_ty)?.into());
        }

        // Enum values are heap pointers, but the VM compares their enum name,
        // variant and fields. Dispatch Eq/Ne to the structural runtime helper
        // instead of comparing addresses.
        if matches!(op, Operator::Eq | Operator::Ne)
            && lv.is_pointer_value()
            && rv.is_pointer_value()
            && (self.enum_infos.contains_key(left_ty.name())
                || self.enum_infos.contains_key(right_ty.name()))
        {
            let info = if left_ty.name() == right_ty.name() {
                self.enum_infos.get(left_ty.name()).cloned()
            } else {
                None
            };
            let non_null = !lv.into_pointer_value().is_null() && !rv.into_pointer_value().is_null();
            if let Some(info) = info {
                if non_null {
                    let equals = self.compile_enum_structural_eq(lv, rv, &info)?;
                    if *op == Operator::Eq {
                        return Ok(equals.into());
                    }
                    let ne = self
                        .builder
                        .build_not(equals, "enum.ne")
                        .map_err(|e| format!("build_not enum.ne failed: {:?}", e))?;
                    return Ok(ne.into());
                }
            }
            let equals = native_bridge::emit_native_call(
                self.context,
                &self.builder,
                &self.module,
                "Enum_equals",
                &[lv, rv],
                &[left_ty.clone(), right_ty.clone()],
                Some(&Type::simple("bool")),
            )?;
            if *op == Operator::Eq {
                return Ok(equals);
            }
            let ne = self
                .builder
                .build_not(equals.into_int_value(), "enum.ne")
                .map_err(|e| format!("build_not enum.ne failed: {:?}", e))?;
            return Ok(ne.into());
        }

        // Pointer comparison (e.g., entries == null, entries != null)
        if lv.is_pointer_value() && rv.is_pointer_value() {
            let l = lv.into_pointer_value();
            let r = rv.into_pointer_value();
            match op {
                Operator::Eq => {
                    let cmp = self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::EQ, l, r, "ptr.eq")
                        .map_err(|e| format!("build_int_compare ptr failed: {:?}", e))?;
                    return Ok(cmp.into());
                }
                Operator::Ne => {
                    let cmp = self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::NE, l, r, "ptr.ne")
                        .map_err(|e| format!("build_int_compare ptr failed: {:?}", e))?;
                    return Ok(cmp.into());
                }
                Operator::Lt | Operator::Le | Operator::Gt | Operator::Ge => {
                    // Generic/typed-pointer comparisons: compare addresses using
                    // unsigned ordering to keep a well-formed i1 result.
                    let pred = match op {
                        Operator::Lt => inkwell::IntPredicate::ULT,
                        Operator::Le => inkwell::IntPredicate::ULE,
                        Operator::Gt => inkwell::IntPredicate::UGT,
                        Operator::Ge => inkwell::IntPredicate::UGE,
                        _ => unreachable!(),
                    };
                    let cmp = self
                        .builder
                        .build_int_compare(pred, l, r, "ptr.rel")
                        .map_err(|e| format!("build_int_compare ptr rel failed: {:?}", e))?;
                    return Ok(cmp.into());
                }
                _ => {}
            }
        }

        // Struct comparison (string == string) - compare length and pointer
        if lv.is_struct_value() && rv.is_struct_value() {
            let ls = lv.into_struct_value();
            let rs = rv.into_struct_value();
            if ls.get_type() == rs.get_type()
                && self.is_string_struct(&BasicValueEnum::StructValue(ls))
            {
                let l_len = self
                    .builder
                    .build_extract_value(ls, 0, "l.len")
                    .map_err(|e| format!("extract l.len failed: {:?}", e))?;
                let r_len = self
                    .builder
                    .build_extract_value(rs, 0, "r.len")
                    .map_err(|e| format!("extract r.len failed: {:?}", e))?;
                let l_ptr = self
                    .builder
                    .build_extract_value(ls, 1, "l.ptr")
                    .map_err(|e| format!("extract l.ptr failed: {:?}", e))?;
                let r_ptr = self
                    .builder
                    .build_extract_value(rs, 1, "r.ptr")
                    .map_err(|e| format!("extract r.ptr failed: {:?}", e))?;
                match op {
                    Operator::Eq => {
                        let len_eq = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                l_len.into_int_value(),
                                r_len.into_int_value(),
                                "len.eq",
                            )
                            .map_err(|e| format!("build_int_compare len failed: {:?}", e))?;
                        let ptr_eq = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                l_ptr.into_pointer_value(),
                                r_ptr.into_pointer_value(),
                                "ptr.eq",
                            )
                            .map_err(|e| format!("build_int_compare ptr failed: {:?}", e))?;
                        let result = self
                            .builder
                            .build_and(len_eq, ptr_eq, "str.eq")
                            .map_err(|e| format!("build and failed: {:?}", e))?;
                        return Ok(result.into());
                    }
                    Operator::Ne => {
                        let len_eq = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                l_len.into_int_value(),
                                r_len.into_int_value(),
                                "len.eq",
                            )
                            .map_err(|e| format!("build_int_compare len failed: {:?}", e))?;
                        let ptr_eq = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                l_ptr.into_pointer_value(),
                                r_ptr.into_pointer_value(),
                                "ptr.eq",
                            )
                            .map_err(|e| format!("build_int_compare ptr failed: {:?}", e))?;
                        let eq_val = self
                            .builder
                            .build_and(len_eq, ptr_eq, "str.eq.tmp")
                            .map_err(|e| format!("build and failed: {:?}", e))?;
                        let result = self
                            .builder
                            .build_not(eq_val, "str.ne")
                            .map_err(|e| format!("build not failed: {:?}", e))?;
                        return Ok(result.into());
                    }
                    Operator::Lt | Operator::Le | Operator::Gt | Operator::Ge => {
                        // Lexicographic ordering: compare overlapping bytes,
                        // then fall back to length when prefixes are equal.
                        let i32_ty = self.context.i32_type();
                        let memcmp = self.declare_memcmp();
                        let llen = l_len.into_int_value();
                        let rlen = r_len.into_int_value();
                        let lt = self.builder.build_int_compare(inkwell::IntPredicate::SLT, llen, rlen, "str.ltlen")
                            .map_err(|e| format!("str lt len failed: {:?}", e))?;
                        let min_len = self.builder.build_select(lt, llen, rlen, "str.minlen")
                            .map_err(|e| format!("str minlen failed: {:?}", e))?.into_int_value();
                        let call = self.builder.build_call(
                            memcmp,
                            &[l_ptr.into_pointer_value().into(), r_ptr.into_pointer_value().into(), min_len.into()],
                            "str.memcmp",
                        ).map_err(|e| format!("str memcmp failed: {:?}", e))?;
                        let c = match call.try_as_basic_value() {
                            inkwell::values::ValueKind::Basic(v) if v.is_int_value() => {
                                v.into_int_value()
                            }
                            _ => return Err("str memcmp returned no integer value".to_string()),
                        };
                        let zero = i32_ty.const_zero();
                        let c_ne = self.builder.build_int_compare(inkwell::IntPredicate::NE, c, zero, "str.cne")
                            .map_err(|e| format!("str cne failed: {:?}", e))?;
                        let pred = match op {
                            Operator::Lt => inkwell::IntPredicate::SLT,
                            Operator::Le => inkwell::IntPredicate::SLE,
                            Operator::Gt => inkwell::IntPredicate::SGT,
                            Operator::Ge => inkwell::IntPredicate::SGE,
                            _ => unreachable!(),
                        };
                        let c_cmp = self.builder.build_int_compare(pred, c, zero, "str.ccmp")
                            .map_err(|e| format!("str ccmp failed: {:?}", e))?;
                        let len_pred = match op {
                            Operator::Lt => inkwell::IntPredicate::SLT,
                            Operator::Le => inkwell::IntPredicate::SLE,
                            Operator::Gt => inkwell::IntPredicate::SGT,
                            Operator::Ge => inkwell::IntPredicate::SGE,
                            _ => unreachable!(),
                        };
                        let len_cmp = self.builder.build_int_compare(len_pred, llen, rlen, "str.lencmp")
                            .map_err(|e| format!("str lencmp failed: {:?}", e))?;
                        let result = self.builder.build_select(c_ne, c_cmp, len_cmp, "str.rel")
                            .map_err(|e| format!("str rel failed: {:?}", e))?;
                        return Ok(result);
                    }
                    _ => {}
                }
            }
        }

        if let Some(v) = self.compile_binary_num_cmp(op, lv, rv, is_comparison)? {
            return Ok(v);
        }

        Err(format!(
            "codegen: unsupported binary operand types: {:?} {:?} op {:?} in {:?}",
            lv.get_type(),
            rv.get_type(),
            op,
            self.builder.get_insert_block().and_then(|b| b.get_parent())
                .and_then(|f| f.get_name().to_str().ok().map(|s| s.to_string()))
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Literal, Span};
    use inkwell::context::Context;
    use inkwell::AddressSpace;

    fn backend_with_named_function<'ctx>(context: &'ctx Context) -> LlvmBackend<'ctx> {
        let backend = LlvmBackend::new(context, "binary-test");
        let f = backend.module.add_function(
            "check_operands",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        backend
    }

    #[test]
    fn string_plus_scalar_concatenates_instead_of_adding_lengths() {
        let source = r#"
            public fn main(): void {
                let s: string = "n=" + 5;
                io::println(s);
            }
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let ast = crate::parser::parse(tokens).expect("parse");
        let typed = crate::analyzer::analyze(&ast).expect("analyze");
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "concat-test");
        backend.declare_natives();
        let main = typed
            .declarations
            .iter()
            .find_map(|d| match d {
                crate::ast::Declaration::Function(f) if f.name == "main" => Some(f),
                _ => None,
            })
            .expect("main");
        backend.compile_main(main).expect("compile");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("titrate_string_concat") && ir.contains("toString"),
            "the scalar must be rendered via toString before concatenation: {}",
            ir
        );
        assert!(
            !ir.contains("add i64 %sv.0"),
            "concatenation must not add the scalar to the string length: {}",
            ir
        );
    }

    #[test]
    fn string_equals_char_literal_compares_text() {
        // The VM compares `"a" == 'a'` as text (true). Lowering the char
        // literal as an i32 and comparing it with the string's length field
        // made every such check false, which broke e.g. Uuid.isValid.
        let source = r#"
            public fn main(): void {
                if ("a" == 'a') {
                    io::println("y");
                }
            }
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let ast = crate::parser::parse(tokens).expect("parse");
        let typed = crate::analyzer::analyze(&ast).expect("analyze");
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "char-cmp-test");
        backend.declare_natives();
        let main = typed
            .declarations
            .iter()
            .find_map(|d| match d {
                crate::ast::Declaration::Function(f) if f.name == "main" => Some(f),
                _ => None,
            })
            .expect("main");
        backend.compile_main(main).expect("compile");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("memcmp"),
            "string vs char must compare content, not length: {}",
            ir
        );
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    #[test]
    fn int_pointer_mismatch_is_error_not_panic() {
        let context = Context::create();
        let backend = backend_with_named_function(&context);
        let l: BasicValueEnum = context.i32_type().const_int(1, false).into();
        let r: BasicValueEnum = context.ptr_type(AddressSpace::default()).const_null().into();

        let err = backend
            .check_operand_categories(
                &Operator::Add,
                &Type::simple("int"),
                &Type::simple("Node"),
                l,
                r,
            )
            .expect_err("int/pointer operands must be rejected");
        assert!(err.contains("Add"), "{}", err);
        assert!(err.contains("integers"), "{}", err);
        assert!(err.contains("int"), "{}", err);
        assert!(err.contains("Node"), "{}", err);
        assert!(err.contains("i32"), "{}", err);
        assert!(err.contains("ptr"), "{}", err);
        assert!(err.contains("check_operands"), "{}", err);
    }

    #[test]
    fn float_int_mismatch_is_error_not_panic() {
        let context = Context::create();
        let backend = backend_with_named_function(&context);
        let l: BasicValueEnum = context.f64_type().const_float(1.0).into();
        let r: BasicValueEnum = context.i32_type().const_int(1, false).into();

        let err = backend
            .check_operand_categories(
                &Operator::Eq,
                &Type::simple("double"),
                &Type::simple("int"),
                l,
                r,
            )
            .expect_err("float/int operands must be rejected");
        assert!(err.contains("floats"), "{}", err);
        assert!(err.contains("double"), "{}", err);
    }

    #[test]
    fn float_pointer_mismatch_is_error_not_panic() {
        let context = Context::create();
        let backend = backend_with_named_function(&context);
        let l: BasicValueEnum = context.f64_type().const_float(1.0).into();
        let r: BasicValueEnum = context
            .ptr_type(AddressSpace::default())
            .const_null()
            .into();

        let err = backend
            .check_operand_categories(
                &Operator::Add,
                &Type::simple("double"),
                &Type::simple("Object"),
                l,
                r,
            )
            .expect_err("float/pointer operands must be rejected");
        assert!(err.contains("floats"), "{}", err);
        assert!(err.contains("Object"), "{}", err);
    }

    #[test]
    fn memcmp_declaration_is_idempotent() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "memcmp-test");
        let first = backend.declare_memcmp();
        let second = backend.declare_memcmp();
        assert_eq!(first, second);
        let name = first.get_name();
        assert_eq!(name.to_str(), Ok("memcmp"));
    }

    #[test]
    fn matching_numeric_operands_are_accepted() {
        let context = Context::create();
        let backend = backend_with_named_function(&context);
        let i32_ty = context.i32_type();
        let l: BasicValueEnum = i32_ty.const_int(1, false).into();
        let r: BasicValueEnum = i32_ty.const_int(2, false).into();
        assert!(backend
            .check_operand_categories(
                &Operator::Add,
                &Type::simple("int"),
                &Type::simple("int"),
                l,
                r,
            )
            .is_ok());

        let f64_ty = context.f64_type();
        let l: BasicValueEnum = f64_ty.const_float(1.0).into();
        let r: BasicValueEnum = f64_ty.const_float(2.0).into();
        assert!(backend
            .check_operand_categories(
                &Operator::Add,
                &Type::simple("double"),
                &Type::simple("double"),
                l,
                r,
            )
            .is_ok());
    }

    #[test]
    fn arithmetic_rejects_pointer_operands() {
        let context = Context::create();
        let backend = backend_with_named_function(&context);
        let null = context.ptr_type(AddressSpace::default()).const_null();

        let err = backend
            .check_operand_categories(
                &Operator::Add,
                &Type::simple("Node"),
                &Type::simple("Node"),
                null.into(),
                null.into(),
            )
            .expect_err("pointer arithmetic must be rejected before building IR");
        assert!(err.contains("numeric"), "{}", err);
        assert!(err.contains("ptr"), "{}", err);
    }

    #[test]
    fn int_width_mismatch_is_error_not_panic() {
        let context = Context::create();
        let backend = backend_with_named_function(&context);
        let l: BasicValueEnum = context.i32_type().const_int(1, false).into();
        let r: BasicValueEnum = context.i64_type().const_int(2, false).into();

        let err = backend
            .check_operand_categories(
                &Operator::Add,
                &Type::simple("int"),
                &Type::simple("long"),
                l,
                r,
            )
            .expect_err("mixed-width integers must be rejected");
        assert!(err.contains("equal width"), "{}", err);
        assert!(err.contains("32") && err.contains("64"), "{}", err);
    }

    #[test]
    fn float_type_mismatch_is_error_not_panic() {
        let context = Context::create();
        let backend = backend_with_named_function(&context);
        let l: BasicValueEnum = context.f32_type().const_float(1.0).into();
        let r: BasicValueEnum = context.f64_type().const_float(2.0).into();

        let err = backend
            .check_operand_categories(
                &Operator::Add,
                &Type::simple("float"),
                &Type::simple("double"),
                l,
                r,
            )
            .expect_err("mixed float types must be rejected");
        assert!(err.contains("matching float types"), "{}", err);
    }

    #[test]
    fn result_null_comparison_coerces_operand_kinds() {
        let context = Context::create();
        let mut backend = backend_with_named_function(&context);
        let int = Expr::Literal(Literal::Int(0), Span::unknown());
        let null = Expr::Literal(Literal::Null, Span::unknown());

        let eq = backend
            .compile_binary(&int, &Operator::Eq, &null)
            .expect("i32 tag vs null pointer must compare, not fail coercion");
        assert!(eq.is_int_value(), "comparison must produce i1");
        assert_eq!(eq.into_int_value().get_type(), context.bool_type());

        let ne = backend
            .compile_binary(&int, &Operator::Ne, &null)
            .expect("i32 tag != null pointer must compare, not fail coercion");
        assert!(ne.is_int_value(), "comparison must produce i1");
    }

    #[test]
    fn pointer_comparison_is_still_accepted() {
        let context = Context::create();
        let backend = backend_with_named_function(&context);
        let null: BasicValueEnum = context.ptr_type(AddressSpace::default()).const_null().into();

        assert!(backend
            .check_operand_categories(
                &Operator::Eq,
                &Type::simple("Node"),
                &Type::simple("Node"),
                null,
                null,
            )
            .is_ok());
    }
}
