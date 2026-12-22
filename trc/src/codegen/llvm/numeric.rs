// Numeric binary operators

use super::LlvmBackend;
use crate::ast::{Expr, Operator, Type, UnOp};
use inkwell::AddressSpace;
use inkwell::types::{BasicType, BasicTypeEnum, FloatType};
use inkwell::values::{BasicValueEnum, IntValue, PointerValue};

/// Float bit widths by LLVM spelling. Unknown types are rejected by coercion
/// instead of being guessed, so we never emit an invalid `fpext`/`fptrunc`.
fn float_type_bits(ft: FloatType<'_>) -> Option<u32> {
    match ft.print_to_string().to_string().as_str() {
        "half" => Some(16),
        "float" => Some(32),
        "double" => Some(64),
        "x86_fp80" => Some(80),
        "fp128" | "ppc_fp128" => Some(128),
        _ => None,
    }
}

impl<'ctx> LlvmBackend<'ctx> {
    /// Coerce operands so arithmetic and comparison instructions don't
    /// trigger LLVM assertion failures. The narrower type is extended to the
    /// wider type (signed for ints, extended for floats). int+float mixes
    /// convert the int to float.
    pub(super) fn coerce_binary_operands(
        &self,
        lv: BasicValueEnum<'ctx>,
        rv: BasicValueEnum<'ctx>,
    ) -> Result<(BasicValueEnum<'ctx>, BasicValueEnum<'ctx>), String> {
        if lv.get_type() == rv.get_type() {
            return Ok((lv, rv));
        }
        // Both int: widen the narrower one. A bool (i1) is 0/1, never a
        // sign bit: sign-extending true would make it -1 and `v == true`
        // compare against all-ones. Other narrow ints are signed.
        if lv.is_int_value() && rv.is_int_value() {
            let l = lv.into_int_value();
            let r = rv.into_int_value();
            let l_bits = l.get_type().get_bit_width();
            let r_bits = r.get_type().get_bit_width();
            if l_bits < r_bits {
                let l2 = if l_bits == 1 {
                    self.builder
                        .build_int_z_extend(l, r.get_type(), "coerce.zext")
                        .map_err(|e| format!("build_int_z_extend coerce failed: {:?}", e))?
                } else {
                    self.builder
                        .build_int_s_extend(l, r.get_type(), "coerce.sext")
                        .map_err(|e| format!("build_int_s_extend coerce failed: {:?}", e))?
                };
                Ok((l2.into(), rv))
            } else {
                let r2 = if r_bits == 1 {
                    self.builder
                        .build_int_z_extend(r, l.get_type(), "coerce.zext")
                        .map_err(|e| format!("build_int_z_extend coerce failed: {:?}", e))?
                } else {
                    self.builder
                        .build_int_s_extend(r, l.get_type(), "coerce.sext")
                        .map_err(|e| format!("build_int_s_extend coerce failed: {:?}", e))?
                };
                Ok((lv, r2.into()))
            }
        } else if lv.is_float_value() && rv.is_float_value() {
            // Both float: extend the narrower one. Never call build_float_ext
            // when the widths are equal but the types differ (that would be a
            // truncation and trip an LLVM assertion).
            let l = lv.into_float_value();
            let r = rv.into_float_value();
            let l_bits = float_type_bits(l.get_type()).ok_or_else(|| {
                format!(
                    "codegen: unsupported float type {} in coercion",
                    l.get_type().print_to_string()
                )
            })?;
            let r_bits = float_type_bits(r.get_type()).ok_or_else(|| {
                format!(
                    "codegen: unsupported float type {} in coercion",
                    r.get_type().print_to_string()
                )
            })?;
            if l_bits < r_bits {
                let l2 = self
                    .builder
                    .build_float_ext(l, r.get_type(), "coerce.fext")
                    .map_err(|e| format!("build_float_ext coerce failed: {:?}", e))?;
                Ok((l2.into(), rv))
            } else if r_bits < l_bits {
                let r2 = self
                    .builder
                    .build_float_ext(r, l.get_type(), "coerce.fext")
                    .map_err(|e| format!("build_float_ext coerce failed: {:?}", e))?;
                Ok((lv, r2.into()))
            } else {
                Err(format!(
                    "codegen: cannot coerce distinct float types of equal width: {} and {}",
                    l.get_type().print_to_string(),
                    r.get_type().print_to_string()
                ))
            }
        } else if lv.is_int_value() && rv.is_float_value() {
            // int + float: convert int to float.
            let l = lv.into_int_value();
            let r_ty = rv.into_float_value().get_type();
            let l2 = self
                .builder
                .build_signed_int_to_float(l, r_ty, "coerce.itof")
                .map_err(|e| format!("build_signed_int_to_float coerce failed: {:?}", e))?;
            Ok((l2.into(), rv))
        } else if lv.is_float_value() && rv.is_int_value() {
            // float + int: convert int to float.
            let r = rv.into_int_value();
            let l_ty = lv.into_float_value().get_type();
            let r2 = self
                .builder
                .build_signed_int_to_float(r, l_ty, "coerce.itof")
                .map_err(|e| format!("build_signed_int_to_float coerce failed: {:?}", e))?;
            Ok((lv, r2.into()))
        } else if lv.is_int_value() && rv.is_pointer_value() {
            // The VM compares a pointer-typed value (an interface method's
            // generic return, a fat pointer) against a plain number by
            // reinterpreting the pointer bits as that number. Mirror it.
            self.coerce_int_and_pointer(lv.into_int_value(), rv.into_pointer_value(), true)
        } else if lv.is_pointer_value() && rv.is_int_value() {
            self.coerce_int_and_pointer(rv.into_int_value(), lv.into_pointer_value(), false)
        } else {
            // Returning mismatched operands here makes the panicking
            // `into_int_value`/`into_float_value` accessors downstream blow up
            // with no source context. Fail here instead.
            let func = self
                .builder
                .get_insert_block()
                .and_then(|b| b.get_parent())
                .and_then(|f| f.get_name().to_str().ok().map(|s| s.to_string()))
                .unwrap_or_else(|| "?".into());
            Err(format!(
                "codegen: cannot coerce binary operands of different types: {} and {} in function {}",
                lv.get_type().print_to_string().to_string(),
                rv.get_type().print_to_string().to_string(),
                func
            ))
        }
    }

    /// Coerce an int/pointer pair to a common type, preserving the caller's
    /// left/right order. The pointer is widened from the int with `inttoptr`
    /// unless the int is wider than an address, in which case the pointer is
    /// narrowed into it with `ptrtoint`.
    fn coerce_int_and_pointer(
        &self,
        iv: IntValue<'ctx>,
        pv: PointerValue<'ctx>,
        int_is_left: bool,
    ) -> Result<(BasicValueEnum<'ctx>, BasicValueEnum<'ctx>), String> {
        let ptr_bits = if cfg!(target_pointer_width = "64") {
            64
        } else {
            32
        };
        if iv.get_type().get_bit_width() > ptr_bits {
            let widened = self
                .builder
                .build_ptr_to_int(pv, iv.get_type(), "coerce.ptoi")
                .map_err(|e| format!("build_ptr_to_int coerce failed: {:?}", e))?;
            Ok(if int_is_left {
                (iv.into(), widened.into())
            } else {
                (widened.into(), iv.into())
            })
        } else {
            let widened = self
                .builder
                .build_int_to_ptr(iv, pv.get_type(), "coerce.itop")
                .map_err(|e| format!("build_int_to_ptr coerce failed: {:?}", e))?;
            Ok(if int_is_left {
                (widened.into(), pv.into())
            } else {
                (pv.into(), widened.into())
            })
        }
    }

    /// Compile an integer binary operation.
    pub(super) fn compile_int_binary(
        &mut self,
        op: &Operator,
        l: IntValue<'ctx>,
        r: IntValue<'ctx>,
        ty: &Type,
    ) -> Result<IntValue<'ctx>, String> {
        // LLVM asserts when integer operands of different widths reach a
        // binary instruction. Reject the mismatch with source-facing context.
        if l.get_type() != r.get_type() {
            return Err(format!(
                "codegen: integer {:?} operands must have equal widths, got {} and {} bits",
                op,
                l.get_type().get_bit_width(),
                r.get_type().get_bit_width()
            ));
        }
        use inkwell::IntPredicate::*;
        match op {
            Operator::Add => self
                .builder
                .build_int_add(l, r, "add")
                .map_err(|e| format!("build_int_add failed: {:?}", e)),
            Operator::Sub => self
                .builder
                .build_int_sub(l, r, "sub")
                .map_err(|e| format!("build_int_sub failed: {:?}", e)),
            Operator::Mul => self
                .builder
                .build_int_mul(l, r, "mul")
                .map_err(|e| format!("build_int_mul failed: {:?}", e)),
            Operator::Div | Operator::Mod => {
                // The VM raises a catchable error on division by zero, so the
                // native backend must throw at runtime instead of failing the
                // compile (LLVM would constant-fold a zero divisor to poison).
                if r.get_zero_extended_constant() == Some(0) {
                    self.emit_divide_by_zero(op)?;
                    let fn_val = self
                        .builder
                        .get_insert_block()
                        .and_then(|b| b.get_parent())
                        .ok_or("codegen: division outside a function")?;
                    let dead = self.context.append_basic_block(fn_val, "div.dead");
                    self.builder.position_at_end(dead);
                    return Ok(l.get_type().const_zero());
                }
                if r.get_zero_extended_constant().is_none() {
                    let fn_val = self
                        .builder
                        .get_insert_block()
                        .and_then(|b| b.get_parent())
                        .ok_or("codegen: division outside a function")?;
                    let is_zero = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::EQ,
                            r,
                            r.get_type().const_zero(),
                            "div.is.zero",
                        )
                        .map_err(|e| format!("build_int_compare div zero failed: {:?}", e))?;
                    let cont = self.context.append_basic_block(fn_val, "div.cont");
                    let throwing = self.context.append_basic_block(fn_val, "div.throw");
                    self.builder
                        .build_conditional_branch(is_zero, throwing, cont)
                        .map_err(|e| format!("build_conditional_branch div failed: {:?}", e))?;
                    self.builder.position_at_end(throwing);
                    self.emit_divide_by_zero(op)?;
                    self.builder.position_at_end(cont);
                }
                // Signed or unsigned depending on type.
                if Self::is_unsigned_type(ty) {
                    if *op == Operator::Div {
                        self.builder
                            .build_int_unsigned_div(l, r, "udiv")
                            .map_err(|e| format!("build_int_unsigned_div failed: {:?}", e))
                    } else {
                        self.builder
                            .build_int_unsigned_rem(l, r, "urem")
                            .map_err(|e| format!("build_int_unsigned_rem failed: {:?}", e))
                    }
                } else {
                    // `INT_MIN / -1` and `INT_MIN % -1` are undefined in LLVM
                    // (sdiv/srem overflow) but defined by the VM: it wraps, so
                    // the quotient is INT_MIN and the remainder is 0. Compute
                    // with a safe divisor and select the wrapped result.
                    let width = r.get_type().get_bit_width();
                    let minus_one = r.get_type().const_all_ones();
                    // Signed minimum = 1 << (width - 1). Built as an
                    // arbitrary-precision constant so widths above 64 (i128
                    // for vast) do not overflow a Rust u64 shift.
                    let sign_bit = width - 1;
                    let mut words = vec![0u64; (width as usize).div_ceil(64)];
                    words[(sign_bit / 64) as usize] = 1u64 << (sign_bit % 64);
                    let min = r.get_type().const_int_arbitrary_precision(&words);
                    let is_minus_one = self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::EQ, r, minus_one, "div.is.minus.one")
                        .map_err(|e| format!("build_int_compare div -1 failed: {:?}", e))?;
                    let is_min = self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::EQ, l, min, "div.is.min")
                        .map_err(|e| format!("build_int_compare div min failed: {:?}", e))?;
                    let overflow = self
                        .builder
                        .build_and(is_minus_one, is_min, "div.overflow")
                        .map_err(|e| format!("build_and div overflow failed: {:?}", e))?;
                    let safe_divisor = self
                        .builder
                        .build_select(overflow, r.get_type().const_int(1, false), r, "div.safe")
                        .map_err(|e| format!("build_select div divisor failed: {:?}", e))?
                        .into_int_value();
                    let computed = if *op == Operator::Div {
                        self.builder
                            .build_int_signed_div(l, safe_divisor, "sdiv")
                            .map_err(|e| format!("build_int_signed_div failed: {:?}", e))?
                    } else {
                        self.builder
                            .build_int_signed_rem(l, safe_divisor, "srem")
                            .map_err(|e| format!("build_int_signed_rem failed: {:?}", e))?
                    };
                    let wrapped = if *op == Operator::Div {
                        l
                    } else {
                        r.get_type().const_zero()
                    };
                    self.builder
                        .build_select(overflow, wrapped, computed, "div.wrapped")
                        .map_err(|e| format!("build_select div result failed: {:?}", e))
                        .map(|v| v.into_int_value())
                }
            }
            Operator::Eq => self
                .builder
                .build_int_compare(EQ, l, r, "eq")
                .map_err(|e| format!("build_int_compare eq failed: {:?}", e)),
            Operator::Ne => self
                .builder
                .build_int_compare(NE, l, r, "ne")
                .map_err(|e| format!("build_int_compare ne failed: {:?}", e)),
            Operator::Lt => {
                let pred = if Self::is_unsigned_type(ty) { ULT } else { SLT };
                self.builder
                    .build_int_compare(pred, l, r, "lt")
                    .map_err(|e| format!("build_int_compare lt failed: {:?}", e))
            }
            Operator::Gt => {
                let pred = if Self::is_unsigned_type(ty) { UGT } else { SGT };
                self.builder
                    .build_int_compare(pred, l, r, "gt")
                    .map_err(|e| format!("build_int_compare gt failed: {:?}", e))
            }
            Operator::Le => {
                let pred = if Self::is_unsigned_type(ty) { ULE } else { SLE };
                self.builder
                    .build_int_compare(pred, l, r, "le")
                    .map_err(|e| format!("build_int_compare le failed: {:?}", e))
            }
            Operator::Ge => {
                let pred = if Self::is_unsigned_type(ty) { UGE } else { SGE };
                self.builder
                    .build_int_compare(pred, l, r, "ge")
                    .map_err(|e| format!("build_int_compare ge failed: {:?}", e))
            }
            Operator::BitAnd => self
                .builder
                .build_and(l, r, "band")
                .map_err(|e| format!("build_and failed: {:?}", e)),
            Operator::BitOr => self
                .builder
                .build_or(l, r, "bor")
                .map_err(|e| format!("build_or failed: {:?}", e)),
            Operator::BitXor => self
                .builder
                .build_xor(l, r, "bxor")
                .map_err(|e| format!("build_xor failed: {:?}", e)),
            Operator::BitShl => {
                let r = self.mask_shift_amount(r, l.get_type().get_bit_width())?;
                self.builder
                    .build_left_shift(l, r, "shl")
                    .map_err(|e| format!("build_left_shift failed: {:?}", e))
            }
            Operator::BitShr | Operator::BitUshr => {
                let r = self.mask_shift_amount(r, l.get_type().get_bit_width())?;
                if Self::is_unsigned_type(ty) || *op == Operator::BitUshr {
                    self.builder
                        .build_right_shift(l, r, false, "ushr")
                        .map_err(|e| format!("build_right_shift ushr failed: {:?}", e))
                } else {
                    self.builder
                        .build_right_shift(l, r, true, "sshr")
                        .map_err(|e| format!("build_right_shift sshr failed: {:?}", e))
                }
            }
            Operator::And | Operator::Or => {
                Err("codegen: short-circuit operators are not integer operations".into())
            }
        }
    }

    /// Throw the VM's catchable division-by-zero error from generated code.
    /// Stores a string payload in the shared exception globals and either
    /// branches to the enclosing catch block or returns from the function.
    fn emit_divide_by_zero(&mut self, op: &Operator) -> Result<(), String> {
        let message = if *op == Operator::Div {
            "Division by zero"
        } else {
            "Remainder division by zero"
        };
        let payload = self.make_string_global(message);
        let payload = self.string_value_to_basic(payload)?;
        let size = payload
            .get_type()
            .size_of()
            .ok_or_else(|| "codegen: cannot size division-by-zero payload".to_string())?;
        let malloc_fn = self.get_function("titrate_malloc")?;
        let raw = self
            .builder
            .build_call(malloc_fn, &[size.into()], "divzero.slot")
            .map_err(|e| format!("division-by-zero malloc failed: {:?}", e))?;
        let slot = match raw.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => v.into_pointer_value(),
            _ => return Err("division-by-zero malloc returned no value".to_string()),
        };
        self.builder
            .build_store(slot, payload)
            .map_err(|e| format!("store division-by-zero payload failed: {:?}", e))?;
        let exception_global = self.get_exception_global();
        self.builder
            .build_store(exception_global, slot)
            .map_err(|e| format!("store division-by-zero exception failed: {:?}", e))?;
        let flag = self.get_exception_flag();
        self.builder
            .build_store(flag, self.context.bool_type().const_all_ones())
            .map_err(|e| format!("store division-by-zero flag failed: {:?}", e))?;
        let local_catch = self.catch_stack.last().filter(|ctx| {
            self.builder
                .get_insert_block()
                .and_then(|b| b.get_parent())
                == ctx.catch_block.get_parent()
        });
        if let Some(ctx) = local_catch {
            self.builder
                .build_unconditional_branch(ctx.catch_block)
                .map_err(|e| format!("branch to catch failed: {:?}", e))?;
        } else {
            self.build_throw_return()?;
        }
        Ok(())
    }

    /// Map a comparison operator to its LLVM float predicate, or return
    /// `None` if the operator is not a comparison (i.e. arithmetic).
    pub(super) fn float_compare_predicate(op: &Operator) -> Option<inkwell::FloatPredicate> {
        use inkwell::FloatPredicate::*;
        match op {
            Operator::Eq => Some(OEQ),
            // `NaN != x` is true in the VM. `ONE` would be false because it
            // requires an ordered pair, so use the unordered predicate.
            Operator::Ne => Some(UNE),
            Operator::Lt => Some(OLT),
            Operator::Gt => Some(OGT),
            Operator::Le => Some(OLE),
            Operator::Ge => Some(OGE),
            _ => None,
        }
    }

    /// Mask a shift amount to `width - 1` so LLVM never sees a poison shift.
    /// Matches the VM's `wrapping_shl`/`wrapping_shr` semantics for amounts at
    /// or beyond the operand width.
    fn mask_shift_amount(
        &self,
        r: inkwell::values::IntValue<'ctx>,
        width: u32,
    ) -> Result<inkwell::values::IntValue<'ctx>, String> {
        let mask = r.get_type().const_int((width - 1) as u64, false);
        self.builder
            .build_and(r, mask, "shift.mask")
            .map_err(|e| format!("build_and shift mask failed: {:?}", e))
    }

    /// Compile a float binary operation (arithmetic only — comparisons are
    /// handled in `compile_binary` because they produce i1, not float).
    pub(super) fn compile_float_binary(
        &self,
        op: &Operator,
        l: inkwell::values::FloatValue<'ctx>,
        r: inkwell::values::FloatValue<'ctx>,
    ) -> Result<inkwell::values::FloatValue<'ctx>, String> {
        if l.get_type() != r.get_type() {
            return Err(format!(
                "codegen: float {:?} operands must have matching types, got {} and {}",
                op,
                l.get_type().print_to_string(),
                r.get_type().print_to_string()
            ));
        }
        match op {
            Operator::Add => self
                .builder
                .build_float_add(l, r, "fadd")
                .map_err(|e| format!("build_float_add failed: {:?}", e)),
            Operator::Sub => self
                .builder
                .build_float_sub(l, r, "fsub")
                .map_err(|e| format!("build_float_sub failed: {:?}", e)),
            Operator::Mul => self
                .builder
                .build_float_mul(l, r, "fmul")
                .map_err(|e| format!("build_float_mul failed: {:?}", e)),
            Operator::Div => self
                .builder
                .build_float_div(l, r, "fdiv")
                .map_err(|e| format!("build_float_div failed: {:?}", e)),
            Operator::Mod => self
                .builder
                .build_float_rem(l, r, "frem")
                .map_err(|e| format!("build_float_rem failed: {:?}", e)),
            _ => Err(format!("codegen: unsupported float operator {:?}", op)),
        }
    }

    /// Compile a short-circuit logical operator (&& or ||).
    /// If `is_or` is true, this is ||; otherwise it's &&.
    pub(super) fn compile_short_circuit(
        &mut self,
        left: &Expr,
        right: &Expr,
        is_or: bool,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let i1_ty = self.context.bool_type();
        let current_block = self
            .builder
            .get_insert_block()
            .ok_or("codegen: no insert block for short-circuit")?;
        let rhs_block = self
            .context
            .insert_basic_block_after(current_block, "logic.rhs");
        let end_block = self
            .context
            .insert_basic_block_after(rhs_block, "logic.end");

        let lv_val = self.compile_expr(left)?;
        let lv = if lv_val.is_int_value() {
            let int_val = lv_val.into_int_value();
            if int_val.get_type() == self.context.bool_type() {
                int_val
            } else {
                let zero = int_val.get_type().const_int(0, false);
                self.builder
                    .build_int_compare(inkwell::IntPredicate::NE, int_val, zero, "sc.bool")
                    .map_err(|e| format!("build_int_compare sc bool coercion failed: {:?}", e))?
            }
        } else if lv_val.is_struct_value() {
            // Coerce struct to bool: check if data pointer is non-null.
            if let BasicValueEnum::StructValue(sv) = lv_val {
                let st = sv.get_type();
                if st.count_fields() == 2 {
                    if let Some(BasicTypeEnum::PointerType(_)) = st.get_field_type_at_index(1) {
                        let ptr_val = self
                            .builder
                            .build_extract_value(sv, 1, "cond.ptr")
                            .map_err(|e| format!("extract failed: {:?}", e))?
                            .into_pointer_value();
                        let null_ptr = self.context.ptr_type(AddressSpace::default()).const_null();
                        self.builder
                            .build_int_compare(
                                inkwell::IntPredicate::NE,
                                ptr_val,
                                null_ptr,
                                "cond.bool",
                            )
                            .map_err(|e| format!("icmp failed: {:?}", e))?
                    } else {
                        return Err("codegen: logical operand must be bool".into());
                    }
                } else {
                    return Err("codegen: logical operand must be bool".into());
                }
            } else {
                return Err("codegen: logical operand must be bool".into());
            }
        } else {
            return Err(format!(
                "codegen: logical left operand must be bool, got {:?}",
                lv_val.get_type()
            ));
        };

        // compile_expr(left) may have created blocks (ternary, nested &&/||, etc.)
        // and moved the builder. Re-capture so the PHI references the correct
        // predecessor — the block where the conditional branch is actually built.
        let current_block = self
            .builder
            .get_insert_block()
            .ok_or("codegen: no insert block after left in short-circuit")?;

        if is_or {
            // ||: if left is true, short-circuit to end with true.
            self.builder
                .build_conditional_branch(lv, end_block, rhs_block)
                .map_err(|e| format!("build_cond_br or failed: {:?}", e))?;
        } else {
            // &&: if left is false, short-circuit to end with false.
            self.builder
                .build_conditional_branch(lv, rhs_block, end_block)
                .map_err(|e| format!("build_cond_br and failed: {:?}", e))?;
        }

        // RHS block: evaluate right, then go to end.
        self.builder.position_at_end(rhs_block);
        let rv_val = self.compile_expr(right)?;
        let rv = if rv_val.is_int_value() {
            let int_val = rv_val.into_int_value();
            if int_val.get_type() == self.context.bool_type() {
                int_val
            } else {
                let zero = int_val.get_type().const_int(0, false);
                self.builder
                    .build_int_compare(inkwell::IntPredicate::NE, int_val, zero, "sc.rhs.bool")
                    .map_err(|e| {
                        format!("build_int_compare sc rhs bool coercion failed: {:?}", e)
                    })?
            }
        } else if rv_val.is_struct_value() {
            if let BasicValueEnum::StructValue(sv) = rv_val {
                let st = sv.get_type();
                if st.count_fields() == 2 {
                    if let Some(BasicTypeEnum::PointerType(_)) = st.get_field_type_at_index(1) {
                        let ptr_val = self
                            .builder
                            .build_extract_value(sv, 1, "cond.ptr")
                            .map_err(|e| format!("extract failed: {:?}", e))?
                            .into_pointer_value();
                        let null_ptr = self.context.ptr_type(AddressSpace::default()).const_null();
                        self.builder
                            .build_int_compare(
                                inkwell::IntPredicate::NE,
                                ptr_val,
                                null_ptr,
                                "cond.bool",
                            )
                            .map_err(|e| format!("icmp failed: {:?}", e))?
                    } else {
                        return Err("codegen: logical operand must be bool".into());
                    }
                } else {
                    return Err("codegen: logical operand must be bool".into());
                }
            } else {
                return Err("codegen: logical operand must be bool".into());
            }
        } else {
            return Err(format!(
                "codegen: logical right operand must be bool, got {:?}",
                rv_val.get_type()
            ));
        };
        let rhs_block_now = self
            .builder
            .get_insert_block()
            .ok_or("codegen: no insert block after rhs")?;
        self.builder
            .build_unconditional_branch(end_block)
            .map_err(|e| format!("build_br end failed: {:?}", e))?;

        // End block: phi together the results.
        self.builder.position_at_end(end_block);
        let phi = self
            .builder
            .build_phi(i1_ty, "logic.result")
            .map_err(|e| format!("build_phi failed: {:?}", e))?;
        let short_circuit_val = i1_ty.const_int(if is_or { 1 } else { 0 }, false);
        phi.add_incoming(&[(&short_circuit_val, current_block), (&rv, rhs_block_now)]);

        Ok(phi.as_basic_value())
    }

    /// Lower a value to an `i1` truthiness test, mirroring the VM's
    /// `Value::is_truthy`: numbers are true when non-zero, strings and
    /// containers are true when their `{ i64, ptr }` slot is non-empty /
    /// non-null, and a null pointer is false.
    pub(super) fn compile_truthiness(
        &mut self,
        v: BasicValueEnum<'ctx>,
    ) -> Result<IntValue<'ctx>, String> {
        if v.is_int_value() {
            let i = v.into_int_value();
            if i.get_type() == self.context.bool_type() {
                return Ok(i);
            }
            let zero = i.get_type().const_zero();
            return self
                .builder
                .build_int_compare(inkwell::IntPredicate::NE, i, zero, "truthy.int")
                .map_err(|e| format!("build_int_compare truthiness failed: {:?}", e));
        }
        if v.is_float_value() {
            // `x != 0.0` is true for NaN, so use the unordered predicate to
            // match the VM's `*v != 0.0`.
            let f = v.into_float_value();
            let zero = f.get_type().const_zero();
            return self
                .builder
                .build_float_compare(inkwell::FloatPredicate::UNE, f, zero, "truthy.float")
                .map_err(|e| format!("build_float_compare truthiness failed: {:?}", e));
        }
        if v.is_struct_value() {
            let sv = v.into_struct_value();
            let st = sv.get_type();
            if st.count_fields() == 2 {
                let field0 = st.get_field_type_at_index(0).unwrap();
                let field1 = st.get_field_type_at_index(1).unwrap();
                if let (BasicTypeEnum::IntType(_), BasicTypeEnum::PointerType(_)) = (field0, field1)
                {
                    // A `{ i64, ptr }` slot is null only when BOTH words are
                    // zero; a boxed scalar is `{ value, 0 }`.
                    let len = self
                        .builder
                        .build_extract_value(sv, 0, "truthy.len")
                        .map_err(|e| format!("extract truthy.len failed: {:?}", e))?
                        .into_int_value();
                    let ptr = self
                        .builder
                        .build_extract_value(sv, 1, "truthy.ptr")
                        .map_err(|e| format!("extract truthy.ptr failed: {:?}", e))?
                        .into_pointer_value();
                    let len_nonzero = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::NE,
                            len,
                            len.get_type().const_zero(),
                            "truthy.len.nz",
                        )
                        .map_err(|e| format!("icmp truthy.len failed: {:?}", e))?;
                    let null_ptr = self.context.ptr_type(AddressSpace::default()).const_null();
                    let ptr_nonnull = self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::NE, ptr, null_ptr, "truthy.ptr.nn")
                        .map_err(|e| format!("icmp truthy.ptr failed: {:?}", e))?;
                    return self
                        .builder
                        .build_or(len_nonzero, ptr_nonnull, "truthy.slot")
                        .map_err(|e| format!("build_or truthiness failed: {:?}", e));
                }
                // Interface fat pointer `{ ptr, ptr }`: the object word is
                // the handle, so a non-null first field is truthy.
                if let (BasicTypeEnum::PointerType(_), _) = (field0, field1) {
                    let obj = self
                        .builder
                        .build_extract_value(sv, 0, "truthy.obj")
                        .map_err(|e| format!("extract truthy.obj failed: {:?}", e))?
                        .into_pointer_value();
                    let null_ptr = self.context.ptr_type(AddressSpace::default()).const_null();
                    return self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::NE, obj, null_ptr, "truthy.obj.nn")
                        .map_err(|e| format!("icmp truthy.obj failed: {:?}", e));
                }
            }
            return Err(format!(
                "codegen: unary '!' cannot test truthiness of {}",
                st.print_to_string()
            ));
        }
        if v.is_pointer_value() {
            let p = v.into_pointer_value();
            let null_ptr = self.context.ptr_type(AddressSpace::default()).const_null();
            return self
                .builder
                .build_int_compare(inkwell::IntPredicate::NE, p, null_ptr, "truthy.ptr")
                .map_err(|e| format!("icmp truthy.ptr failed: {:?}", e));
        }
        Err(format!(
            "codegen: unary '!' cannot test truthiness of {}",
            v.get_type().print_to_string()
        ))
    }

    /// Compile a unary expression.
    pub(super) fn compile_unary(&mut self, op: &UnOp, operand: &Expr) -> Result<BasicValueEnum<'ctx>, String> {
        let v = self.compile_expr(operand)?;
        match op {
            UnOp::Neg => {
                if v.is_float_value() {
                    let f = v.into_float_value();
                    let neg = self
                        .builder
                        .build_float_neg(f, "fneg")
                        .map_err(|e| format!("build_float_neg failed: {:?}", e))?;
                    Ok(neg.into())
                } else if v.is_int_value() {
                    let i = v.into_int_value();
                    let zero = i.get_type().const_int(0, false);
                    let neg = self
                        .builder
                        .build_int_sub(zero, i, "ineg")
                        .map_err(|e| format!("build_int_sub neg failed: {:?}", e))?;
                    Ok(neg.into())
                } else {
                    Err(format!(
                        "codegen: unary '-' requires a numeric operand, got {}",
                        v.get_type().print_to_string()
                    ))
                }
            }
            UnOp::Not => {
                // `!x` is `!truthiness(x)`, matching the VM, which applies
                // `Value::is_truthy` to every non-bool operand.
                let truthy = self.compile_truthiness(v)?;
                let not = self
                    .builder
                    .build_not(truthy, "lnot")
                    .map_err(|e| format!("build_not failed: {:?}", e))?;
                Ok(not.into())
            }
            UnOp::BitNot => {
                if !v.is_int_value() {
                    return Err(format!(
                        "codegen: unary '~' requires an integer operand, got {}",
                        v.get_type().print_to_string()
                    ));
                }
                let i = v.into_int_value();
                let not = self
                    .builder
                    .build_not(i, "bnot")
                    .map_err(|e| format!("build_not bit failed: {:?}", e))?;
                Ok(not.into())
            }
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Literal, Span};
    use inkwell::context::Context;

    fn backend_with_block<'ctx>(context: &'ctx Context) -> LlvmBackend<'ctx> {
        let backend = LlvmBackend::new(context, "unary-test");
        backend.declare_natives();
        let f = backend
            .module
            .add_function("unary_test_fn", context.void_type().fn_type(&[], false), None);
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        backend
    }

    #[test]
    fn float_ne_predicate_is_unordered() {
        // A NaN is not equal to anything, including itself (`x != x` must be
        // true). `ONE` suppresses that result because NaN compares unordered.
        let ne = LlvmBackend::float_compare_predicate(&Operator::Ne)
            .expect("Ne is a float comparison");
        assert_eq!(ne, inkwell::FloatPredicate::UNE);
        // Ordered equality must stay: `NaN == NaN` is false in the VM.
        let eq = LlvmBackend::float_compare_predicate(&Operator::Eq)
            .expect("Eq is a float comparison");
        assert_eq!(eq, inkwell::FloatPredicate::OEQ);
    }

    #[test]
    fn unary_neg_rejects_pointer_operand() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let operand = Expr::Literal(Literal::Null, Span::unknown());

        let err = backend
            .compile_unary(&UnOp::Neg, &operand)
            .expect_err("negating a pointer must be an error, not a panic");
        assert!(err.contains("numeric"), "{}", err);
        assert!(err.contains("ptr"), "{}", err);
    }

    #[test]
    fn unary_not_lowers_string_struct_operand_by_truthiness() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let operand = Expr::Literal(Literal::String("x".into()), Span::unknown());

        // `!string` is legal in the VM (empty string is falsy), so lowering
        // must produce an i1 truthiness test instead of rejecting the struct.
        let value = backend
            .compile_unary(&UnOp::Not, &operand)
            .expect("logical-not on a string struct must lower, not error");
        assert_eq!(value.into_int_value().get_type(), context.bool_type());
    }

    #[test]
    fn unary_bitnot_rejects_float_operand() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let operand = Expr::Literal(Literal::Float(1.5), Span::unknown());

        let err = backend
            .compile_unary(&UnOp::BitNot, &operand)
            .expect_err("bitwise-not on a float must be an error, not a panic");
        assert!(err.contains("integer"), "{}", err);
    }

    /// Build a backend whose function takes `param_ty` and returns its
    /// first parameter as a non-constant value, so casts emit real
    /// instructions instead of folding into unused constant expressions.
    fn backend_with_param<'ctx>(
        context: &'ctx Context,
        param_ty: inkwell::types::BasicTypeEnum<'ctx>,
    ) -> (LlvmBackend<'ctx>, BasicValueEnum<'ctx>) {
        let backend = LlvmBackend::new(context, "coerce-param-test");
        let f = backend.module.add_function(
            "coerce_param_fn",
            context.void_type().fn_type(&[param_ty.into()], false),
            None,
        );
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        let param = f.get_nth_param(0).expect("param");
        (backend, param)
    }

    #[test]
    fn coerce_int_to_pointer_uses_inttoptr() {
        // A 32-bit int is narrower than an address, so the int side is
        // widened into the pointer type, mirroring the VM's dynamic compare
        // of a pointer-typed interface return against a number.
        let context = Context::create();
        let (backend, i) = backend_with_param(&context, context.i32_type().into());
        let ptr = context.ptr_type(AddressSpace::default()).const_null();

        let (l, r) = backend
            .coerce_binary_operands(i, ptr.into())
            .expect("int/pointer operands must coerce");
        assert!(l.is_pointer_value() && r.is_pointer_value());
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("inttoptr"), "{}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    #[test]
    fn coerce_wider_int_from_pointer_uses_ptrtoint() {
        // i128 is wider than any address, so the pointer is narrowed into it.
        let context = Context::create();
        let (backend, i) = backend_with_param(&context, context.i128_type().into());
        // A non-constant pointer so ptrtoint emits an instruction instead of
        // folding to an unused constant.
        let ptr = backend
            .builder
            .build_alloca(context.i8_type(), "slot")
            .expect("alloca");

        let (l, r) = backend
            .coerce_binary_operands(ptr.into(), i)
            .expect("pointer/wider-int operands must coerce");
        assert!(l.is_int_value() && r.is_int_value());
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("ptrtoint"), "{}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    #[test]
    fn coerce_accepts_matching_int_operands() {
        let context = Context::create();
        let backend = LlvmBackend::new(&context, "coerce-test");
        let a = context.i32_type().const_int(1, false);
        let b = context.i32_type().const_int(2, false);

        let (l, r) = backend
            .coerce_binary_operands(a.into(), b.into())
            .expect("matching int operands should coerce");
        assert!(l.is_int_value() && r.is_int_value());
    }

    #[test]
    fn int_binary_rejects_width_mismatch() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let l = context.i32_type().const_int(1, false);
        let r = context.i64_type().const_int(2, false);

        let err = backend
            .compile_int_binary(&Operator::Add, l, r, &Type::simple("int"))
            .expect_err("mixed-width integers must be rejected before LLVM asserts");
        assert!(err.contains("equal widths"), "{}", err);
        assert!(err.contains("32") && err.contains("64"), "{}", err);
    }

    #[test]
    fn int_binary_throws_on_zero_divisor() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let one = context.i32_type().const_int(1, false);
        let zero = context.i32_type().const_zero();

        // LLVM would fold this to poison; the VM raises a catchable error, so
        // the lowering emits the throw globals instead of a division.
        backend
            .compile_int_binary(&Operator::Div, one, zero, &Type::simple("int"))
            .expect("constant division by zero must lower to a throw");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("__titrate_exception"), "{}", ir);
        assert!(ir.contains("__titrate_thrown"), "{}", ir);
    }

    #[test]
    fn int_binary_masks_oversized_shift() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let one = context.i32_type().const_int(1, false);
        let thirty_two = context.i32_type().const_int(32, false);

        // LLVM treats a shift by the operand width as poison; the VM's
        // wrapping_shl masks the amount, so the lowering must too (1 << 32 == 1).
        let shifted = backend
            .compile_int_binary(&Operator::BitShl, one, thirty_two, &Type::simple("int"))
            .expect("shift at the operand width must be masked, not rejected");
        assert_eq!(shifted.get_type(), context.i32_type());
        backend.builder.build_return(None).expect("return");
        assert!(backend.module.verify().is_ok(), "invalid IR after masked shift");
    }

    /// `vast` lowers to i128. Building the signed-minimum divisor guard with a
    /// Rust `1u64 << (width - 1)` overflowed for width 128; the constant must be
    /// an arbitrary-precision LLVM value instead.
    #[test]
    fn int_binary_i128_division_and_modulo_do_not_overflow() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let ty = context.i128_type();
        for op in [Operator::Div, Operator::Mod] {
            let l = ty.const_int(7, false);
            let r = ty.const_int(2, false);
            let v = backend
                .compile_int_binary(&op, l, r, &Type::simple("vast"))
                .unwrap_or_else(|e| panic!("i128 {:?} failed: {}", op, e));
            assert_eq!(v.get_type(), ty);
        }
        backend.builder.build_return(None).expect("return");
        assert!(
            backend.module.verify().is_ok(),
            "invalid IR after i128 division/modulo"
        );
    }

    #[test]
    fn int_binary_masks_oversized_shift_for_i128() {
        let context = Context::create();
        let mut backend = backend_with_block(&context);
        let ty = context.i128_type();
        let one = ty.const_int(1, false);
        let width = ty.const_int(128, false);

        let shifted = backend
            .compile_int_binary(&Operator::BitShl, one, width, &Type::simple("vast"))
            .expect("i128 shift at the operand width must be masked");
        assert_eq!(shifted.get_type(), ty);
        backend.builder.build_return(None).expect("return");
        assert!(backend.module.verify().is_ok(), "invalid IR after i128 shift");
    }

    #[test]
    fn float_binary_rejects_type_mismatch() {
        let context = Context::create();
        let backend = backend_with_block(&context);
        let l = context.f32_type().const_float(1.0);
        let r = context.f64_type().const_float(2.0);

        let err = backend
            .compile_float_binary(&Operator::Add, l, r)
            .expect_err("mixed float types must be rejected before LLVM asserts");
        assert!(err.contains("matching types"), "{}", err);
    }
}

