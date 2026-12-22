// Binary comparison lowering (strings, structs, numerics)

use super::enum_codegen::EnumInfo;
use super::{LlvmBackend};
use crate::ast::Operator;
use inkwell::module::Linkage;
use inkwell::types::BasicTypeEnum;
use inkwell::values::BasicValueEnum;

impl<'ctx> LlvmBackend<'ctx> {
    /// String structs are `{ int, ptr }`; a length field that is not an int
    /// cannot be used for any comparison. When the field is handed to
    /// `memcmp(i8*, i8*, i64)`, it must specifically be i64 — a narrower field
    /// (e.g. an enum's `{ i32, ptr }`) would trip an LLVM signature assertion.
    fn require_string_len_field(
        &self,
        val: &BasicValueEnum<'ctx>,
        side: &str,
        require_i64: bool,
    ) -> Result<(), String> {
        if let BasicValueEnum::StructValue(sv) = val {
            if let Some(BasicTypeEnum::IntType(it)) = sv.get_type().get_field_type_at_index(0) {
                if !require_i64 || it == self.context.i64_type() {
                    return Ok(());
                }
                return Err(format!(
                    "codegen: {} string-like struct length field must be i64, got {}",
                    side,
                    it.print_to_string()
                ));
            }
        }
        let func = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .map(|f| f.get_name().to_str().map(|s| s.to_string()).unwrap_or_default())
            .unwrap_or_default();
        Err(format!(
            "codegen: {} string operand must be an {{int, ptr}} struct, got {} in function {}",
            side,
            val.get_type().print_to_string(),
            func
        ))
    }

    /// Declare (once) the C `memcmp(i8*, i8*, i64) -> i32` used for string
    /// content comparisons.
    pub(super) fn declare_memcmp(&mut self) -> inkwell::values::FunctionValue<'ctx> {
        let memcmp_fn_name = "memcmp";
        if let Some(f) = self.module.get_function(memcmp_fn_name) {
            return f;
        }
        let i32_ty = self.context.i32_type();
        let i8_ptr_ty = self.context.ptr_type(inkwell::AddressSpace::default());
        let fn_type = i32_ty.fn_type(
            &[
                i8_ptr_ty.into(),
                i8_ptr_ty.into(),
                self.context.i64_type().into(),
            ],
            false,
        );
        self.module.add_function(
            memcmp_fn_name,
            fn_type,
            Some(inkwell::module::Linkage::External),
        )
    }

    /// `memcmp` requires valid pointers even when the compared length is zero.
    /// A null string slot degrades to `{ 0, null }`, so substitute a zero byte
    /// for null operands before calling it.
    fn nonnull_memcmp_ptr(
        &self,
        ptr: inkwell::values::PointerValue<'ctx>,
        name: &str,
    ) -> Result<inkwell::values::PointerValue<'ctx>, String> {
        let i8_ty = self.context.i8_type();
        let is_null = self
            .builder
            .build_int_compare(
                inkwell::IntPredicate::EQ,
                ptr,
                ptr.get_type().const_null(),
                &format!("{}.is.null", name),
            )
            .map_err(|e| format!("{} null check failed: {:?}", name, e))?;
        let zero_byte = self.module.add_global(
            i8_ty,
            Some(inkwell::AddressSpace::default()),
            "memcmp.zero.byte",
        );
        zero_byte.set_initializer(&i8_ty.const_zero());
        zero_byte.set_constant(true);
        self.builder
            .build_select(is_null, zero_byte.as_pointer_value(), ptr, name)
            .map(|v| v.into_pointer_value())
            .map_err(|e| format!("{} select failed: {:?}", name, e))
    }

    pub(super) fn compile_binary_str_cmp(&mut self, op: &Operator, lv: BasicValueEnum<'ctx>, rv: BasicValueEnum<'ctx>, is_str_cmp: bool) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        if is_str_cmp {
            // A container slot `{int, ptr}` and an interface/closure fat
            // pointer `{ptr, ptr}` hold the same object word in different
            // fields: the string-like slot keeps it in field 1, the fat
            // pointer in field 0. The VM compares the underlying objects
            // dynamically, so equate those words for equality instead of
            // rejecting the fat pointer's pointer-typed "length" field as a
            // malformed string.
            if matches!(op, Operator::Eq | Operator::Ne) {
                let is_fat_ptr = |v: &BasicValueEnum<'ctx>| -> bool {
                    if let BasicValueEnum::StructValue(sv) = v {
                        let st = sv.get_type();
                        st.count_fields() == 2
                            && st
                                .get_field_type_at_index(0)
                                .is_some_and(|t| t.is_pointer_type())
                            && st
                                .get_field_type_at_index(1)
                                .is_some_and(|t| t.is_pointer_type())
                    } else {
                        false
                    }
                };
                let pair = if lv.is_struct_value()
                    && self.is_i64_string_struct(&lv)
                    && is_fat_ptr(&rv)
                {
                    Some((lv, rv))
                } else if rv.is_struct_value()
                    && self.is_i64_string_struct(&rv)
                    && is_fat_ptr(&lv)
                {
                    Some((rv, lv))
                } else {
                    None
                };
                if let Some((str_val, fat_val)) = pair {
                    let obj = self
                        .builder
                        .build_extract_value(str_val.into_struct_value(), 1, "obj.ptr")
                        .map_err(|e| format!("extract obj.ptr failed: {:?}", e))?
                        .into_pointer_value();
                    let fat_obj = self
                        .builder
                        .build_extract_value(fat_val.into_struct_value(), 0, "fat.obj")
                        .map_err(|e| format!("extract fat.obj failed: {:?}", e))?
                        .into_pointer_value();
                    let pred = if *op == Operator::Eq {
                        inkwell::IntPredicate::EQ
                    } else {
                        inkwell::IntPredicate::NE
                    };
                    return Ok(Some(
                        self.builder
                            .build_int_compare(pred, obj, fat_obj, "obj.cmp")
                            .map_err(|e| format!("icmp obj failed: {:?}", e))?
                            .into(),
                    ));
                }
            }
            // Only the memcmp path below needs an i64 length. A `{ i32, ptr }`
            // enum payload compared to `null` or an integer uses field 0/1
            // directly, so a narrow int field is valid here.
            if lv.is_struct_value() {
                self.require_string_len_field(&lv, "left", false)?;
            }
            if rv.is_struct_value() {
                self.require_string_len_field(&rv, "right", false)?;
            }
            // Mixed struct vs non-struct: extract length from struct and compare
            if (lv.is_struct_value() && !rv.is_struct_value())
                || (!lv.is_struct_value() && rv.is_struct_value())
            {
                let (struct_val, other_val, struct_is_left) = if lv.is_struct_value() {
                    (lv, rv, true)
                } else {
                    (rv, lv, false)
                };
                let sv = struct_val.into_struct_value();
                if self.is_string_struct(&struct_val) {
                    let len_val = self
                        .builder
                        .build_extract_value(sv, 0, "s.len")
                        .map_err(|e| format!("extract s.len failed: {:?}", e))?;
                    if other_val.is_int_value() {
                        let (l, r) = if struct_is_left {
                            self.coerce_binary_operands(len_val, other_val)?
                        } else {
                            self.coerce_binary_operands(other_val, len_val)?
                        };
                        let pred = match op {
                            Operator::Eq => inkwell::IntPredicate::EQ,
                            Operator::Ne => inkwell::IntPredicate::NE,
                            Operator::Lt => inkwell::IntPredicate::SLT,
                            Operator::Gt => inkwell::IntPredicate::SGT,
                            Operator::Le => inkwell::IntPredicate::SLE,
                            Operator::Ge => inkwell::IntPredicate::SGE,
                            _ => unreachable!(),
                        };
                        let (l, r) = if struct_is_left { (l, r) } else { (r, l) };
                        let pred = if struct_is_left {
                            pred
                        } else {
                            match op {
                                Operator::Lt => inkwell::IntPredicate::SGT,
                                Operator::Gt => inkwell::IntPredicate::SLT,
                                Operator::Le => inkwell::IntPredicate::SGE,
                                Operator::Ge => inkwell::IntPredicate::SLE,
                                _ => pred,
                            }
                        };
                        return Ok(Some(self
                            .builder
                            .build_int_compare(pred, l.into_int_value(), r.into_int_value(), "cmp")
                            .map_err(|e| format!("icmp: {:?}", e))?
                            .into()));
                    }
                    if other_val.is_float_value() {
                        let f64_ty = self.context.f64_type();
                        let len_f = self
                            .builder
                            .build_signed_int_to_float(len_val.into_int_value(), f64_ty, "to_f64")
                            .map_err(|e| format!("sitofp: {:?}", e))?;
                        let of = other_val.into_float_value();
                        let of = if of.get_type() != f64_ty {
                            self.builder
                                .build_float_ext(of, f64_ty, "ext")
                                .map_err(|e| format!("fpext: {:?}", e))?
                        } else {
                            of
                        };
                        let fpred = match op {
                            Operator::Eq => inkwell::FloatPredicate::OEQ,
                            Operator::Ne => inkwell::FloatPredicate::UNE,
                            Operator::Lt => inkwell::FloatPredicate::OLT,
                            Operator::Gt => inkwell::FloatPredicate::OGT,
                            Operator::Le => inkwell::FloatPredicate::OLE,
                            Operator::Ge => inkwell::FloatPredicate::OGE,
                            _ => unreachable!(),
                        };
                        let (lf, rf) = if struct_is_left {
                            (len_f, of)
                        } else {
                            (of, len_f)
                        };
                        let fpred = if struct_is_left {
                            fpred
                        } else {
                            match op {
                                Operator::Eq => inkwell::FloatPredicate::OEQ,
                                Operator::Ne => inkwell::FloatPredicate::UNE,
                                Operator::Lt => inkwell::FloatPredicate::OGT,
                                Operator::Gt => inkwell::FloatPredicate::OLT,
                                Operator::Le => inkwell::FloatPredicate::OGE,
                                Operator::Ge => inkwell::FloatPredicate::OLE,
                                _ => fpred,
                            }
                        };
                        return Ok(Some(self
                            .builder
                            .build_float_compare(fpred, lf, rf, "cmp")
                            .map_err(|e| format!("fcmp: {:?}", e))?
                            .into()));
                    }
                    if other_val.is_pointer_value() {
                        let data_ptr = self
                            .builder
                            .build_extract_value(sv, 1, "s.ptr")
                            .map_err(|e| format!("extract s.ptr failed: {:?}", e))?
                            .into_pointer_value();
                        let pred = match op {
                            Operator::Eq => inkwell::IntPredicate::EQ,
                            Operator::Ne => inkwell::IntPredicate::NE,
                            _ => return Err("unsupported op for struct vs pointer".into()),
                        };
                        let (lp, rp) = if struct_is_left {
                            (data_ptr, other_val.into_pointer_value())
                        } else {
                            (other_val.into_pointer_value(), data_ptr)
                        };
                        let mut cmp = self
                            .builder
                            .build_int_compare(pred, lp, rp, "cmp")
                            .map_err(|e| format!("icmp: {:?}", e))?;
                        // A `{i64, ptr}` slot is null only when BOTH words are
                        // zero: a boxed scalar is `{value, 0}` and must not
                        // compare equal to null just because its shape word is
                        // null. A null slot degraded to a string renders
                        // through the dedicated "null" buffer, which still
                        // counts as null; a user-written "null" literal uses a
                        // different global and is unaffected. Only a
                        // comparison against the null pointer cares about the
                        // sentinel; other pointers (class handles) keep their
                        // ordinary pointer equality result.
                        if other_val.into_pointer_value().is_null() {
                            let sentinel = self.is_null_string_sentinel(data_ptr)?;
                            let len = self
                                .builder
                                .build_extract_value(sv, 0, "s.len")
                                .map_err(|e| format!("extract s.len failed: {:?}", e))?
                                .into_int_value();
                            let len_zero = self
                                .builder
                                .build_int_compare(
                                    inkwell::IntPredicate::EQ,
                                    len,
                                    len.get_type().const_zero(),
                                    "len.zero",
                                )
                                .map_err(|e| format!("icmp len failed: {:?}", e))?;
                            let ptr_eq = self
                                .builder
                                .build_int_compare(
                                    inkwell::IntPredicate::EQ,
                                    lp,
                                    rp,
                                    "ptr.eq",
                                )
                                .map_err(|e| format!("icmp ptr failed: {:?}", e))?;
                            let eq = self
                                .builder
                                .build_and(len_zero, ptr_eq, "null.words")
                                .map_err(|e| format!("and null words failed: {:?}", e))?;
                            let is_null = self
                                .builder
                                .build_or(eq, sentinel, "null.is")
                                .map_err(|e| format!("or null sentinel failed: {:?}", e))?;
                            cmp = if *op == Operator::Eq {
                                is_null
                            } else {
                                self.builder
                                    .build_not(is_null, "null.not")
                                    .map_err(|e| format!("not: {:?}", e))?
                            };
                        }
                        return Ok(Some(cmp.into()));
                    }
                }
            }
            // `{ i32, ptr }` tag boxes (Variant, enum, Result) share the
            // string shape but field 0 is a tag, not a byte length. Compare
            // them field-wise (tag + payload) instead of routing to memcmp.
            if lv.is_struct_value()
                && rv.is_struct_value()
                && matches!(op, Operator::Eq | Operator::Ne)
                && lv.get_type() == rv.get_type()
                && !self.is_i64_string_struct(&lv)
            {
                let eq = self.emit_enum_value_eq(lv, rv)?;
                let result = if *op == Operator::Eq {
                    eq
                } else {
                    self.builder
                        .build_not(eq, "box.ne")
                        .map_err(|e| format!("not box.ne failed: {:?}", e))?
                };
                return Ok(Some(result.into()));
            }
            // Ordering of a `{ i32, ptr }` tag box must not reach the
            // string block below, which compares `{int, ptr}` structs with
            // memcmp and would pass an i32 tag as the i64 byte count.
            // Order lexicographically: tag first, then payload address.
            if lv.is_struct_value()
                && rv.is_struct_value()
                && lv.get_type() == rv.get_type()
                && !self.is_i64_string_struct(&lv)
                && lv
                    .into_struct_value()
                    .get_type()
                    .get_field_type_at_index(0)
                    .is_some_and(|t| t.is_int_type())
                && matches!(
                    op,
                    Operator::Lt | Operator::Gt | Operator::Le | Operator::Ge
                )
            {
                let (tag_pred, ptr_pred) = match op {
                    Operator::Lt => (inkwell::IntPredicate::SLT, inkwell::IntPredicate::ULT),
                    Operator::Gt => (inkwell::IntPredicate::SGT, inkwell::IntPredicate::UGT),
                    Operator::Le => (inkwell::IntPredicate::SLE, inkwell::IntPredicate::ULE),
                    Operator::Ge => (inkwell::IntPredicate::SGE, inkwell::IntPredicate::UGE),
                    _ => unreachable!(),
                };
                let ls = lv.into_struct_value();
                let rs = rv.into_struct_value();
                let lt = self
                    .builder
                    .build_extract_value(ls, 0, "box.ltag")
                    .map_err(|e| format!("box ltag failed: {:?}", e))?
                    .into_int_value();
                let rt = self
                    .builder
                    .build_extract_value(rs, 0, "box.rtag")
                    .map_err(|e| format!("box rtag failed: {:?}", e))?
                    .into_int_value();
                let lp = self
                    .builder
                    .build_extract_value(ls, 1, "box.lpay")
                    .map_err(|e| format!("box lpay failed: {:?}", e))?
                    .into_pointer_value();
                let rp = self
                    .builder
                    .build_extract_value(rs, 1, "box.rpay")
                    .map_err(|e| format!("box rpay failed: {:?}", e))?
                    .into_pointer_value();
                let tag_cmp = self
                    .builder
                    .build_int_compare(tag_pred, lt, rt, "box.tag.cmp")
                    .map_err(|e| format!("box tag cmp failed: {:?}", e))?;
                let tag_eq = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::EQ, lt, rt, "box.tag.eq")
                    .map_err(|e| format!("box tag eq failed: {:?}", e))?;
                let ptr_cmp = self
                    .builder
                    .build_int_compare(ptr_pred, lp, rp, "box.pay.cmp")
                    .map_err(|e| format!("box pay cmp failed: {:?}", e))?;
                let result = self
                    .builder
                    .build_select(tag_eq, ptr_cmp, tag_cmp, "box.ord")
                    .map_err(|e| format!("box ord select failed: {:?}", e))?;
                return Ok(Some(result));
            }
            if lv.is_struct_value()
                && rv.is_struct_value()
                && self.is_i64_string_struct(&lv)
                && self.is_i64_string_struct(&rv)
            {
                // Both operands go through memcmp(i8*, i8*, i64); only here
                // must the length field be exactly i64.
                self.require_string_len_field(&lv, "left", true)?;
                self.require_string_len_field(&rv, "right", true)?;
                let ls = lv.into_struct_value();
                let rs = rv.into_struct_value();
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
                let l_memcmp_ptr =
                    self.nonnull_memcmp_ptr(l_ptr.into_pointer_value(), "l.memcmp.ptr")?;
                let r_memcmp_ptr =
                    self.nonnull_memcmp_ptr(r_ptr.into_pointer_value(), "r.memcmp.ptr")?;

                match op {
                    Operator::Eq | Operator::Ne => {
                        let len_eq = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                l_len.into_int_value(),
                                r_len.into_int_value(),
                                "len.eq",
                            )
                            .map_err(|e| format!("build_int_compare len failed: {:?}", e))?;
                        // Content equality via memcmp: distinct buffers
                        // with identical bytes must compare equal. Compare
                        // only min_len bytes so a shorter buffer is never
                        // over-read; length equality decides the rest.
                        let memcmp_fn = self.declare_memcmp();
                        let l_len_int = l_len.into_int_value();
                        let r_le_l = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::ULE,
                                l_len_int,
                                r_len.into_int_value(),
                                "min.cond",
                            )
                            .map_err(|e| format!("build_int_compare failed: {:?}", e))?;
                        let min_len = self
                            .builder
                            .build_select(
                                r_le_l,
                                l_len_int,
                                r_len.into_int_value(),
                                "min.len",
                            )
                            .map_err(|e| format!("build_select failed: {:?}", e))?;
                        let cmp_result = self
                            .builder
                            .build_call(
                                memcmp_fn,
                                &[l_memcmp_ptr.into(), r_memcmp_ptr.into(), min_len.into()],
                                "memcmp",
                            )
                            .map_err(|e| format!("build_call memcmp failed: {:?}", e))?;
                        let content_eq = match cmp_result.try_as_basic_value() {
                            inkwell::values::ValueKind::Basic(basic_val) => {
                                let i32_ty = self.context.i32_type();
                                self.builder
                                    .build_int_compare(
                                        inkwell::IntPredicate::EQ,
                                        basic_val.into_int_value(),
                                        i32_ty.const_int(0, true),
                                        "content.eq",
                                    )
                                    .map_err(|e| {
                                        format!("build_int_compare failed: {:?}", e)
                                    })?
                            }
                            _ => {
                                return Err(
                                    "codegen: memcmp did not return a value".to_string()
                                )
                            }
                        };
                        let result = if *op == Operator::Eq {
                            self.builder.build_and(len_eq, content_eq, "str.eq")
                        } else {
                            let eq_val = self
                                .builder
                                .build_and(len_eq, content_eq, "str.eq.tmp")
                                .map_err(|e| format!("build_and failed: {:?}", e))?;
                            self.builder.build_not(eq_val, "str.ne")
                        }
                        .map_err(|e| format!("build logic failed: {:?}", e))?;
                        return Ok(Some(result.into()));
                    }
                    _ => {
                        // Ordering comparisons: use memcmp
                        let i32_ty = self.context.i32_type();
                        let i8_ptr_ty = self.context.ptr_type(inkwell::AddressSpace::default());
                        // Declare memcmp(i8*, i8*, i64) -> i32
                        let memcmp_fn_name = "memcmp";
                        let memcmp_fn = if let Some(f) = self.module.get_function(memcmp_fn_name) {
                            f
                        } else {
                            let fn_type = i32_ty.fn_type(
                                &[
                                    i8_ptr_ty.into(),
                                    i8_ptr_ty.into(),
                                    self.context.i64_type().into(),
                                ],
                                false,
                            );
                            self.module.add_function(
                                memcmp_fn_name,
                                fn_type,
                                Some(Linkage::External),
                            )
                        };
                        // min(l_len, r_len) using select: min = r_len <= l_len ? r_len : l_len
                        let r_le_l = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::ULE,
                                l_len.into_int_value(),
                                r_len.into_int_value(),
                                "r.le.l",
                            )
                            .map_err(|e| format!("build_int_compare failed: {:?}", e))?;
                        let min_len = self
                            .builder
                            .build_select(
                                r_le_l,
                                l_len.into_int_value(),
                                r_len.into_int_value(),
                                "min.len",
                            )
                            .map_err(|e| format!("build_select failed: {:?}", e))?;
                        let cmp_result = self
                            .builder
                            .build_call(
                                memcmp_fn,
                                &[
                                    l_memcmp_ptr.into(),
                                    r_memcmp_ptr.into(),
                                    min_len.into_int_value().into(),
                                ],
                                "memcmp",
                            )
                            .map_err(|e| format!("build_call memcmp failed: {:?}", e))?;
                        if let inkwell::values::ValueKind::Basic(basic_val) =
                            cmp_result.try_as_basic_value()
                        {
                            let cmp_int = basic_val.into_int_value();
                            let zero = i32_ty.const_int(0, true);
                            // If memcmp returned 0, strings are equal up to min_len; compare lengths
                            let is_zero = self
                                .builder
                                .build_int_compare(
                                    inkwell::IntPredicate::EQ,
                                    cmp_int,
                                    zero,
                                    "cmp.zero",
                                )
                                .map_err(|e| format!("build_int_compare failed: {:?}", e))?;
                            let len_cmp = match *op {
                                Operator::Lt => self.builder.build_int_compare(
                                    inkwell::IntPredicate::ULT,
                                    l_len.into_int_value(),
                                    r_len.into_int_value(),
                                    "len.lt",
                                ),
                                Operator::Gt => self.builder.build_int_compare(
                                    inkwell::IntPredicate::ULT,
                                    r_len.into_int_value(),
                                    l_len.into_int_value(),
                                    "len.gt",
                                ),
                                Operator::Le => self.builder.build_int_compare(
                                    inkwell::IntPredicate::ULE,
                                    l_len.into_int_value(),
                                    r_len.into_int_value(),
                                    "len.le",
                                ),
                                Operator::Ge => self.builder.build_int_compare(
                                    inkwell::IntPredicate::ULE,
                                    r_len.into_int_value(),
                                    l_len.into_int_value(),
                                    "len.ge",
                                ),
                                _ => unreachable!(),
                            }
                            .map_err(|e| format!("build_int_compare len failed: {:?}", e))?;
                            let memcmp_lt = match *op {
                                Operator::Lt => self.builder.build_int_compare(
                                    inkwell::IntPredicate::SLT,
                                    cmp_int,
                                    zero,
                                    "cmp.lt",
                                ),
                                Operator::Gt => self.builder.build_int_compare(
                                    inkwell::IntPredicate::SGT,
                                    cmp_int,
                                    zero,
                                    "cmp.gt",
                                ),
                                Operator::Le => self.builder.build_int_compare(
                                    inkwell::IntPredicate::SLE,
                                    cmp_int,
                                    zero,
                                    "cmp.le",
                                ),
                                Operator::Ge => self.builder.build_int_compare(
                                    inkwell::IntPredicate::SGE,
                                    cmp_int,
                                    zero,
                                    "cmp.ge",
                                ),
                                _ => unreachable!(),
                            }
                            .map_err(|e| format!("build_int_compare memcmp failed: {:?}", e))?;
                            // Only consult lengths when memcmp reports equal
                            // bytes; otherwise the byte comparison decides.
                            let result = self
                                .builder
                                .build_select(is_zero, len_cmp, memcmp_lt, "str.cmp.result")
                                .map_err(|e| format!("build_select failed: {:?}", e))?;
                            return Ok(Some(result));
                        }
                        return Err("codegen: memcmp did not return a value".to_string());
                    }
                }
            }
        }
        Ok(None)
    }

    pub(super) fn compile_binary_struct_cmp(&mut self, op: &Operator, lv: BasicValueEnum<'ctx>, rv: BasicValueEnum<'ctx>, is_comparison: bool) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        // Handle struct vs other type comparisons before coercion (which can't handle structs).
        if (lv.is_struct_value() || rv.is_struct_value()) && is_comparison {
            let pred_i = |o: &Operator| match o {
                Operator::Eq => inkwell::IntPredicate::EQ,
                Operator::Ne => inkwell::IntPredicate::NE,
                Operator::Lt => inkwell::IntPredicate::SLT,
                Operator::Gt => inkwell::IntPredicate::SGT,
                Operator::Le => inkwell::IntPredicate::SLE,
                Operator::Ge => inkwell::IntPredicate::SGE,
                _ => unreachable!(),
            };
            let fpred = |o: &Operator| match o {
                Operator::Eq => inkwell::FloatPredicate::OEQ,
                Operator::Ne => inkwell::FloatPredicate::UNE,
                Operator::Lt => inkwell::FloatPredicate::OLT,
                Operator::Gt => inkwell::FloatPredicate::OGT,
                Operator::Le => inkwell::FloatPredicate::OLE,
                Operator::Ge => inkwell::FloatPredicate::OGE,
                _ => unreachable!(),
            };
            // Extract i64 length from {i64, ptr} struct
            let extract_len =
                |v: BasicValueEnum<'ctx>| -> Result<inkwell::values::IntValue<'ctx>, String> {
                    if !self.is_string_struct(&v) {
                        return Err("not an {int,ptr} struct".into());
                    }
                    let sv = v.into_struct_value();
                    self.builder
                        .build_extract_value(sv, 0, "len")
                        .map_err(|e| format!("ext: {:?}", e))
                        .map(|v| v.into_int_value())
                };
            // Struct vs Int
            if lv.is_struct_value() && rv.is_int_value() {
                let len = extract_len(lv)?;
                let (l, r) = self.coerce_binary_operands(len.into(), rv)?;
                return Ok(Some(self
                    .builder
                    .build_int_compare(pred_i(op), l.into_int_value(), r.into_int_value(), "cmp")
                    .map_err(|e| format!("icmp: {:?}", e))?
                    .into()));
            }
            if rv.is_struct_value() && lv.is_int_value() {
                let len = extract_len(rv)?;
                let (l, r) = self.coerce_binary_operands(lv, len.into())?;
                let sop = match op {
                    Operator::Lt => Operator::Gt,
                    Operator::Gt => Operator::Lt,
                    Operator::Le => Operator::Ge,
                    Operator::Ge => Operator::Le,
                    x => x.clone(),
                };
                return Ok(Some(self
                    .builder
                    .build_int_compare(pred_i(&sop), l.into_int_value(), r.into_int_value(), "cmp")
                    .map_err(|e| format!("icmp: {:?}", e))?
                    .into()));
            }
            // Struct vs Float
            if lv.is_struct_value() && rv.is_float_value() {
                let len = extract_len(lv)?;
                let f64 = self.context.f64_type();
                let lf = self
                    .builder
                    .build_signed_int_to_float(len, f64, "f")
                    .map_err(|e| format!("sitofp: {:?}", e))?;
                let rf = rv.into_float_value();
                let rf = if rf.get_type() != f64 {
                    self.builder
                        .build_float_ext(rf, f64, "ext")
                        .map_err(|e| format!("fpext: {:?}", e))?
                } else {
                    rf
                };
                return Ok(Some(self
                    .builder
                    .build_float_compare(fpred(op), lf, rf, "cmp")
                    .map_err(|e| format!("fcmp: {:?}", e))?
                    .into()));
            }
            if rv.is_struct_value() && lv.is_float_value() {
                let len = extract_len(rv)?;
                let f64 = self.context.f64_type();
                let lf = lv.into_float_value();
                let lf = if lf.get_type() != f64 {
                    self.builder
                        .build_float_ext(lf, f64, "ext")
                        .map_err(|e| format!("fpext: {:?}", e))?
                } else {
                    lf
                };
                let rf = self
                    .builder
                    .build_signed_int_to_float(len, f64, "f")
                    .map_err(|e| format!("sitofp: {:?}", e))?;
                let sop = match op {
                    Operator::Lt => Operator::Gt,
                    Operator::Gt => Operator::Lt,
                    Operator::Le => Operator::Ge,
                    Operator::Ge => Operator::Le,
                    x => x.clone(),
                };
                return Ok(Some(self
                    .builder
                    .build_float_compare(fpred(&sop), lf, rf, "cmp")
                    .map_err(|e| format!("fcmp: {:?}", e))?
                    .into()));
            }
            // Struct vs Pointer (null check)
            if lv.is_struct_value() && rv.is_pointer_value() && self.is_string_struct(&lv) {
                let sv = lv.into_struct_value();
                let dp = self
                    .builder
                    .build_extract_value(sv, 1, "dp")
                    .map_err(|e| format!("ext: {:?}", e))?
                    .into_pointer_value();
                return Ok(Some(self
                    .builder
                    .build_int_compare(pred_i(op), dp, rv.into_pointer_value(), "cmp")
                    .map_err(|e| format!("icmp: {:?}", e))?
                    .into()));
            }
            if rv.is_struct_value() && lv.is_pointer_value() && self.is_string_struct(&rv) {
                let sv = rv.into_struct_value();
                let dp = self
                    .builder
                    .build_extract_value(sv, 1, "dp")
                    .map_err(|e| format!("ext: {:?}", e))?
                    .into_pointer_value();
                return Ok(Some(self
                    .builder
                    .build_int_compare(pred_i(op), lv.into_pointer_value(), dp, "cmp")
                    .map_err(|e| format!("icmp: {:?}", e))?
                    .into()));
            }
            // Struct vs Struct
            if lv.is_struct_value()
                && rv.is_struct_value()
                && self.is_string_struct(&lv)
                && self.is_string_struct(&rv)
            {
                let lsv = lv.into_struct_value();
                let rsv = rv.into_struct_value();
                if lsv.get_type() == rsv.get_type() && lsv.get_type().count_fields() == 2 {
                    let ll = self
                        .builder
                        .build_extract_value(lsv, 0, "ll")
                        .map_err(|e| format!("ext: {:?}", e))?;
                    let rl = self
                        .builder
                        .build_extract_value(rsv, 0, "rl")
                        .map_err(|e| format!("ext: {:?}", e))?;
                    let lp = self
                        .builder
                        .build_extract_value(lsv, 1, "lp")
                        .map_err(|e| format!("ext: {:?}", e))?
                        .into_pointer_value();
                    let rp = self
                        .builder
                        .build_extract_value(rsv, 1, "rp")
                        .map_err(|e| format!("ext: {:?}", e))?
                        .into_pointer_value();
                    match op {
                        Operator::Eq | Operator::Ne => {
                            let eq = self
                                .builder
                                .build_and(
                                    self.builder
                                        .build_int_compare(
                                            inkwell::IntPredicate::EQ,
                                            ll.into_int_value(),
                                            rl.into_int_value(),
                                            "leq",
                                        )
                                        .map_err(|e| format!("icmp: {:?}", e))?,
                                    self.builder
                                        .build_int_compare(inkwell::IntPredicate::EQ, lp, rp, "peq")
                                        .map_err(|e| format!("icmp: {:?}", e))?,
                                    "eq",
                                )
                                .map_err(|e| format!("and: {:?}", e))?;
                            return Ok(Some(if *op == Operator::Eq {
                                eq
                            } else {
                                self.builder
                                    .build_not(eq, "ne")
                                    .map_err(|e| format!("not: {:?}", e))?
                            }
                            .into()));
                        }
                        _ => {
                            // Ordering of two {len, ptr} structs must be
                            // lexicographic with a length tiebreak; reuse the
                            // memcmp-based lowering instead of comparing lengths.
                            return self.compile_binary_str_cmp(op, lv, rv, true);
                        }
                    }
                }
                // Different struct types: compare data pointers
                let lp = self
                    .builder
                    .build_extract_value(lsv, 1, "lp")
                    .map_err(|e| format!("ext: {:?}", e))?
                    .into_pointer_value();
                let rp = self
                    .builder
                    .build_extract_value(rsv, 1, "rp")
                    .map_err(|e| format!("ext: {:?}", e))?
                    .into_pointer_value();
                let pred = match op {
                    Operator::Eq => inkwell::IntPredicate::EQ,
                    Operator::Ne => inkwell::IntPredicate::NE,
                    _ => return Err("unsupported".into()),
                };
                return Ok(Some(self
                    .builder
                    .build_int_compare(pred, lp, rp, "cmp")
                    .map_err(|e| format!("icmp: {:?}", e))?
                    .into()));
            }
        }
        Ok(None)
    }

    /// Structural equality for two values of the same enum type, lowered
    /// inline. The native bridge marshals compiled enums as opaque object
    /// pointers, so the runtime `Enum_equals` helper only sees addresses and
    /// cannot compare variant fields. Here the tag and (when the variant has
    /// fields) the payload fields are compared directly.
    ///
    /// `shortcut:` fields that are pointers compare by identity, so a nested
    /// enum or an array field compares by address, not contents.
    pub(super) fn compile_enum_structural_eq(
        &mut self,
        lv: BasicValueEnum<'ctx>,
        rv: BasicValueEnum<'ctx>,
        info: &EnumInfo<'ctx>,
    ) -> Result<inkwell::values::IntValue<'ctx>, String> {
        let i32_ty = self.context.i32_type();
        let i1_ty = self.context.bool_type();
        let lp = lv.into_pointer_value();
        let rp = rv.into_pointer_value();

        let load_tag = |b: &Self, p| -> Result<inkwell::values::IntValue<'ctx>, String> {
            let gep = b
                .builder
                .build_struct_gep(info.struct_type, p, 0, "enum.tag.gep")
                .map_err(|e| format!("enum tag gep: {:?}", e))?;
            Ok(b.builder
                .build_load(i32_ty, gep, "enum.tag")
                .map_err(|e| format!("enum tag load: {:?}", e))?
                .into_int_value())
        };
        let lt = load_tag(self, lp)?;
        let rt = load_tag(self, rp)?;
        let tags_eq = self
            .builder
            .build_int_compare(inkwell::IntPredicate::EQ, lt, rt, "enum.tags.eq")
            .map_err(|e| format!("enum tag icmp: {:?}", e))?;

        let has_fields = info.variant_fields.iter().any(|f| !f.is_empty());
        if !has_fields {
            return Ok(tags_eq);
        }

        let func = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or("enum eq: no current function")?;
        let entry = self
            .builder
            .get_insert_block()
            .ok_or("enum eq: no insert block")?;
        let done = self.context.append_basic_block(func, "enum.eq.done");
        let n = info.variant_names.len();
        let checks: Vec<_> = (0..n)
            .map(|i| self.context.append_basic_block(func, &format!("enum.eq.v{}", i)))
            .collect();

        self.builder
            .build_conditional_branch(tags_eq, checks[0], done)
            .map_err(|e| format!("enum eq branch: {:?}", e))?;
        let mut incoming: Vec<(inkwell::values::IntValue<'ctx>, inkwell::basic_block::BasicBlock<'ctx>)> =
            vec![(i1_ty.const_zero(), entry)];

        for i in 0..n {
            self.builder.position_at_end(checks[i]);
            let fields_empty = info.variant_fields[i].is_empty();
            if i + 1 == n {
                // Tags are equal and every earlier variant was ruled out, so
                // this is the active variant.
                if fields_empty {
                    self.builder
                        .build_unconditional_branch(done)
                        .map_err(|e| format!("enum eq br: {:?}", e))?;
                    incoming.push((i1_ty.const_int(1, false), checks[i]));
                } else {
                    let fe = self.emit_enum_fields_eq(info, i, lp, rp)?;
                    self.builder
                        .build_unconditional_branch(done)
                        .map_err(|e| format!("enum eq br: {:?}", e))?;
                    incoming.push((fe, checks[i]));
                }
                continue;
            }
            let is_i = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    lt,
                    i32_ty.const_int(i as u64, false),
                    "enum.is.v",
                )
                .map_err(|e| format!("enum is icmp: {:?}", e))?;
            if fields_empty {
                self.builder
                    .build_conditional_branch(is_i, done, checks[i + 1])
                    .map_err(|e| format!("enum eq branch: {:?}", e))?;
                incoming.push((i1_ty.const_int(1, false), checks[i]));
            } else {
                let cmp = self.context.append_basic_block(func, &format!("enum.eq.cmp{}", i));
                self.builder
                    .build_conditional_branch(is_i, cmp, checks[i + 1])
                    .map_err(|e| format!("enum eq branch: {:?}", e))?;
                self.builder.position_at_end(cmp);
                let fe = self.emit_enum_fields_eq(info, i, lp, rp)?;
                self.builder
                    .build_unconditional_branch(done)
                    .map_err(|e| format!("enum eq br: {:?}", e))?;
                incoming.push((fe, cmp));
            }
        }

        self.builder.position_at_end(done);
        let phi = self
            .builder
            .build_phi(i1_ty, "enum.eq")
            .map_err(|e| format!("enum eq phi: {:?}", e))?;
        let pairs: Vec<(&dyn inkwell::values::BasicValue<'ctx>, inkwell::basic_block::BasicBlock<'ctx>)> =
            incoming.iter().map(|(v, b)| (v as &dyn inkwell::values::BasicValue<'ctx>, *b)).collect();
        phi.add_incoming(&pairs);
        Ok(phi.as_basic_value().into_int_value())
    }

    /// Compare every field of variant `idx` between two enum pointers.
    fn emit_enum_fields_eq(
        &mut self,
        info: &EnumInfo<'ctx>,
        idx: usize,
        lp: inkwell::values::PointerValue<'ctx>,
        rp: inkwell::values::PointerValue<'ctx>,
    ) -> Result<inkwell::values::IntValue<'ctx>, String> {
        let i1_ty = self.context.bool_type();
        let payload_ty = info.variant_payload_types[idx]
            .ok_or("enum variant payload type missing")?;
        let payload_ptr = |b: &Self, p| -> Result<inkwell::values::PointerValue<'ctx>, String> {
            let slot = b
                .builder
                .build_struct_gep(info.struct_type, p, 1, "enum.payload.slot")
                .map_err(|e| format!("enum payload gep: {:?}", e))?;
            Ok(b.builder
                .build_load(b.context.ptr_type(inkwell::AddressSpace::default()), slot, "enum.payload")
                .map_err(|e| format!("enum payload load: {:?}", e))?
                .into_pointer_value())
        };
        let lp_payload = payload_ptr(self, lp)?;
        let rp_payload = payload_ptr(self, rp)?;
        let mut acc = i1_ty.const_int(1, false);
        for (j, (_name, fty)) in info.variant_fields[idx].iter().enumerate() {
            let lf = self
                .builder
                .build_struct_gep(payload_ty, lp_payload, j as u32, "enum.lfield")
                .map_err(|e| format!("enum field gep: {:?}", e))?;
            let rf = self
                .builder
                .build_struct_gep(payload_ty, rp_payload, j as u32, "enum.rfield")
                .map_err(|e| format!("enum field gep: {:?}", e))?;
            let lv = self
                .builder
                .build_load(*fty, lf, "enum.lfield.v")
                .map_err(|e| format!("enum field load: {:?}", e))?;
            let rv = self
                .builder
                .build_load(*fty, rf, "enum.rfield.v")
                .map_err(|e| format!("enum field load: {:?}", e))?;
            let eq = self.emit_enum_value_eq(lv, rv)?;
            acc = self
                .builder
                .build_and(acc, eq, "enum.fields.and")
                .map_err(|e| format!("enum and: {:?}", e))?;
        }
        Ok(acc)
    }

    /// Equality of two already-loaded values, by LLVM type.
    fn emit_enum_value_eq(
        &mut self,
        a: BasicValueEnum<'ctx>,
        b: BasicValueEnum<'ctx>,
    ) -> Result<inkwell::values::IntValue<'ctx>, String> {
        match (a, b) {
            (BasicValueEnum::IntValue(x), BasicValueEnum::IntValue(y)) if x.get_type() == y.get_type() => {
                self.builder
                    .build_int_compare(inkwell::IntPredicate::EQ, x, y, "enum.f.eq")
                    .map_err(|e| format!("enum field icmp: {:?}", e))
            }
            (BasicValueEnum::FloatValue(x), BasicValueEnum::FloatValue(y)) => self
                .builder
                .build_float_compare(inkwell::FloatPredicate::OEQ, x, y, "enum.f.feq")
                .map_err(|e| format!("enum field fcmp: {:?}", e)),
            (BasicValueEnum::PointerValue(x), BasicValueEnum::PointerValue(y)) => self
                .builder
                .build_int_compare(inkwell::IntPredicate::EQ, x, y, "enum.f.ptreq")
                .map_err(|e| format!("enum field ptr icmp: {:?}", e)),
            (BasicValueEnum::StructValue(x), BasicValueEnum::StructValue(y))
                if x.get_type() == y.get_type() =>
            {
                if self.is_i64_string_struct(&BasicValueEnum::StructValue(x)) {
                    return self.emit_enum_string_eq(x, y);
                }
                let i1_ty = self.context.bool_type();
                let mut acc = i1_ty.const_int(1, false);
                for j in 0..x.get_type().count_fields() {
                    let fx = self
                        .builder
                        .build_extract_value(x, j, "enum.fx")
                        .map_err(|e| format!("enum extract: {:?}", e))?;
                    let fy = self
                        .builder
                        .build_extract_value(y, j, "enum.fy")
                        .map_err(|e| format!("enum extract: {:?}", e))?;
                    let eq = self.emit_enum_value_eq(fx, fy)?;
                    acc = self
                        .builder
                        .build_and(acc, eq, "enum.f.and")
                        .map_err(|e| format!("enum and: {:?}", e))?;
                }
                Ok(acc)
            }
            (x, y) if x.get_type() == y.get_type() => Err(format!(
                "enum field equality unsupported for type {}",
                x.get_type().print_to_string()
            )),
            (x, y) => Err(format!(
                "enum field equality type mismatch: {} vs {}",
                x.get_type().print_to_string(),
                y.get_type().print_to_string()
            )),
        }
    }

    /// Compare two `{int, ptr}` string slots by length and content.
    pub(super) fn emit_enum_string_eq(
        &mut self,
        x: inkwell::values::StructValue<'ctx>,
        y: inkwell::values::StructValue<'ctx>,
    ) -> Result<inkwell::values::IntValue<'ctx>, String> {
        let i64_ty = self.context.i64_type();
        let to_i64 = |b: &Self, v: BasicValueEnum<'ctx>| -> Result<inkwell::values::IntValue<'ctx>, String> {
            let iv = v.into_int_value();
            if iv.get_type() == i64_ty {
                Ok(iv)
            } else if iv.get_type().get_bit_width() < 64 {
                b.builder
                    .build_int_z_extend(iv, i64_ty, "enum.len.ext")
                    .map_err(|e| format!("enum len ext: {:?}", e))
            } else {
                b.builder
                    .build_int_truncate(iv, i64_ty, "enum.len.trunc")
                    .map_err(|e| format!("enum len trunc: {:?}", e))
            }
        };
        let llen = to_i64(self, self.builder.build_extract_value(x, 0, "enum.llen").map_err(|e| format!("{:?}", e))?)?;
        let rlen = to_i64(self, self.builder.build_extract_value(y, 0, "enum.rlen").map_err(|e| format!("{:?}", e))?)?;
        let len_eq = self
            .builder
            .build_int_compare(inkwell::IntPredicate::EQ, llen, rlen, "enum.len.eq")
            .map_err(|e| format!("enum len icmp: {:?}", e))?;
        let lp = self.builder.build_extract_value(x, 1, "enum.lstr").map_err(|e| format!("{:?}", e))?.into_pointer_value();
        let rp = self.builder.build_extract_value(y, 1, "enum.rstr").map_err(|e| format!("{:?}", e))?.into_pointer_value();
        let lp = self.nonnull_memcmp_ptr(lp, "enum.lstr")?;
        let rp = self.nonnull_memcmp_ptr(rp, "enum.rstr")?;
        let min_len = self
            .builder
            .build_select(
                self.builder
                    .build_int_compare(inkwell::IntPredicate::ULT, llen, rlen, "enum.len.lt")
                    .map_err(|e| format!("enum len icmp: {:?}", e))?,
                llen,
                rlen,
                "enum.min.len",
            )
            .map_err(|e| format!("enum min len: {:?}", e))?
            .into_int_value();
        let memcmp = self.declare_memcmp();
        let call = self
            .builder
            .build_call(memcmp, &[lp.into(), rp.into(), min_len.into()], "enum.strcmp")
            .map_err(|e| format!("enum memcmp: {:?}", e))?;
        let cmp = match call.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => v.into_int_value(),
            _ => return Err("memcmp returned void".into()),
        };
        let zero = cmp.get_type().const_zero();
        let content_eq = self
            .builder
            .build_int_compare(inkwell::IntPredicate::EQ, cmp, zero, "enum.content.eq")
            .map_err(|e| format!("enum content icmp: {:?}", e))?;
        self.builder
            .build_and(len_eq, content_eq, "enum.str.eq")
            .map_err(|e| format!("enum str and: {:?}", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkwell::context::Context;
    use inkwell::AddressSpace;

    fn backend_with_block<'ctx>(context: &'ctx Context) -> LlvmBackend<'ctx> {
        let backend = LlvmBackend::new(context, "binary-cmp-test");
        let f = backend
            .module
            .add_function("cmp", context.void_type().fn_type(&[], false), None);
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        backend
    }

    fn boxed<'ctx>(context: &'ctx Context, ty: inkwell::types::BasicTypeEnum<'ctx>) -> BasicValueEnum<'ctx> {
        let st = context.struct_type(
            &[ty, context.ptr_type(AddressSpace::default()).into()],
            false,
        );
        st.const_named_struct(&[
            ty.const_zero(),
            context.ptr_type(AddressSpace::default()).const_null().into(),
        ])
        .into()
    }

    #[test]
    fn string_slot_compares_with_interface_fat_pointer() {
        // ArrayList_get of an interface element arrives as a `{i64, ptr}`
        // container slot while the compared value is a `{ptr, ptr}` interface
        // fat pointer. Their object words are field 1 and field 0.
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "binary-cmp-test");
        let ptr_ty = context.ptr_type(AddressSpace::default());
        let str_ty = context.struct_type(&[context.i64_type().into(), ptr_ty.into()], false);
        let fat_ty = context.struct_type(&[ptr_ty.into(), ptr_ty.into()], false);
        // Parameters keep the structs non-constant so the extracts and the
        // comparison stay as real instructions in the printed IR.
        let f = backend.module.add_function(
            "cmp_args",
            context
                .void_type()
                .fn_type(&[str_ty.into(), fat_ty.into()], false),
            None,
        );
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        let str_val = f.get_nth_param(0).expect("str param");
        let fat_val = f.get_nth_param(1).expect("fat param");

        let result = backend
            .compile_binary_str_cmp(&Operator::Eq, str_val, fat_val, true)
            .expect("string slot vs fat pointer must compare")
            .expect("comparison must be lowered");
        assert!(result.is_int_value());
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("icmp eq"), "{}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    /// A boxed scalar slot `{ value, null }` must not compare equal to null:
    /// only a slot whose BOTH words are zero is null.
    #[test]
    fn boxed_scalar_slot_is_not_null() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "binary-cmp-test");
        let ptr_ty = context.ptr_type(AddressSpace::default());
        let slot_ty = context.struct_type(&[context.i64_type().into(), ptr_ty.into()], false);
        let f = backend.module.add_function(
            "cmp_null",
            context.bool_type().fn_type(&[slot_ty.into()], false),
            None,
        );
        backend.builder.position_at_end(context.append_basic_block(f, "entry"));
        let slot = f.get_nth_param(0).expect("slot param");
        // The null literal is a constant null pointer; only then does the
        // comparison take the null-aware path.
        let ptr = ptr_ty.const_null();
        let result = backend
            .compile_binary_str_cmp(&Operator::Eq, slot, ptr.into(), true)
            .expect("slot vs pointer must compare")
            .expect("comparison must be lowered");
        backend.builder.build_return(Some(&result)).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("len.zero"), "null check must test the length word: {}", ir);
        assert!(ir.contains("null.words"), "null check must AND both words: {}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    #[test]
    fn float_fielded_structs_do_not_panic_in_str_cmp() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let left = boxed(&context, context.f64_type().into());
        let right = boxed(&context, context.f64_type().into());

        let result = backend.compile_binary_str_cmp(&Operator::Eq, left, right, true);
        // Hardened string comparison rejects a float length field with a
        // descriptive error instead of reaching an LLVM signature assertion.
        assert!(result.is_err(), "float length field must be rejected");
        let err = result.err().unwrap();
        assert!(err.contains("length field") || err.contains("{int, ptr}"), "error must describe the string shape: {}", err);
    }

    /// A null string slot `{ 0, null }` must not reach `memcmp` with a null
    /// pointer: Windows `memcmp` faults even for a zero-length comparison.
    #[test]
    fn null_string_comparison_uses_nonnull_memcmp_pointers() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let str_ty = context.struct_type(
            &[
                context.i64_type().into(),
                context.ptr_type(AddressSpace::default()).into(),
            ],
            false,
        );
        let null_str = str_ty
            .const_named_struct(&[
                context.i64_type().const_zero().into(),
                context.ptr_type(AddressSpace::default()).const_null().into(),
            ])
            .into();
        backend
            .compile_binary_str_cmp(&Operator::Eq, null_str, null_str, true)
            .expect("null string comparison")
            .expect("string comparison must be lowered");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("memcmp.zero.byte")
                && ir.contains("call i32 @memcmp(ptr @memcmp.zero.byte"),
            "null pointers must be replaced before memcmp: {}",
            ir
        );
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    #[test]
    fn float_fielded_structs_do_not_panic_in_struct_cmp() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let left = boxed(&context, context.f64_type().into());
        let right = boxed(&context, context.f64_type().into());

        let result = backend.compile_binary_struct_cmp(&Operator::Eq, left, right, true);
        assert!(result.is_ok(), "unexpected error: {:?}", result.as_ref().err());
        assert!(result.expect("result").is_none());
    }

    #[test]
    fn float_fielded_struct_vs_pointer_does_not_panic() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let left = boxed(&context, context.f64_type().into());
        let null: BasicValueEnum = context
            .ptr_type(AddressSpace::default())
            .const_null()
            .into();

        let result = backend.compile_binary_struct_cmp(&Operator::Eq, left, null, true);
        assert!(result.is_ok(), "unexpected error: {:?}", result.as_ref().err());
        assert!(result.expect("result").is_none());
    }

    /// A `{ i32, ptr }` box is a tag, not a string length: the string path must
    /// decline it and let the Variant/enum comparison handle its fields.
    #[test]
    fn narrow_len_struct_is_not_string_like() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let left = boxed(&context, context.i32_type().into());
        let right = boxed(&context, context.i64_type().into());

        let result = backend
            .compile_binary_str_cmp(&Operator::Eq, left, right, true)
            .expect("a narrow tag box must not be rejected");
        assert!(result.is_none(), "an i32 tag box must not enter the string path");
    }

    #[test]
    fn variant_box_does_not_enter_string_path() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let left = boxed(&context, context.i32_type().into());
        let right = boxed(&context, context.i32_type().into());

        let result = backend
            .compile_binary_str_cmp(&Operator::Eq, left, right, true)
            .expect("Variant {i32, ptr} equality must not fail")
            .expect("Variant boxes compare field-wise");
        assert!(result.is_int_value());
        let ir = backend.module.print_to_string().to_string();
        assert!(!ir.contains("memcmp"), "Variant equality must not call memcmp: {}", ir);
    }

    #[test]
    fn real_string_still_compares_with_memcmp() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let left = boxed(&context, context.i64_type().into());
        let right = boxed(&context, context.i64_type().into());

        let result = backend
            .compile_binary_str_cmp(&Operator::Eq, left, right, true)
            .expect("string equality must lower")
            .expect("string equality must be lowered");
        assert!(result.is_int_value());
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("@memcmp"), "a real string must compare with memcmp: {}", ir);
    }

    #[test]
    fn string_len_struct_accepts_i32_field() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let left = boxed(&context, context.i32_type().into());
        let right: BasicValueEnum = context.i32_type().const_int(1, false).into();

        let result = backend
            .compile_binary_str_cmp(&Operator::Eq, left, right, true)
            .expect("an i32 tag field is valid when memcmp is not involved");
        assert!(result.expect("comparison must be lowered").is_int_value());
    }

    #[test]
    fn small_struct_vs_null_skips_i64_len_check() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let left = boxed(&context, context.i32_type().into());
        let null: BasicValueEnum = context
            .ptr_type(AddressSpace::default())
            .const_null()
            .into();

        let result = backend
            .compile_binary_str_cmp(&Operator::Eq, left, null, true)
            .expect("a {i32, ptr} result compared to null must not be rejected");
        assert!(result.expect("comparison must be lowered").is_int_value());
    }

    #[test]
    fn i64_len_struct_compares_without_error() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let left = boxed(&context, context.i64_type().into());
        let right = boxed(&context, context.i64_type().into());

        let result = backend.compile_binary_str_cmp(&Operator::Eq, left, right, true);
        assert!(result.is_ok(), "unexpected error: {:?}", result.as_ref().err());
        assert!(result.expect("result").is_some());
    }
}
