//! Direct lowering of a slice of the shared TIR to LLVM IR.
//!
//! This is the first LLVM path that consumes [`crate::tir::TirProgram`]
//! instead of re-deriving semantics from the AST. It reuses the backend's
//! builder, entry-block alloca placement, operand coercion, integer binary
//! emission and value casting, so the TIR path and the AST path share the
//! same low-level behavior.
//!
//! # Proven slice
//!
//! | Construct | Lowered |
//! |-----------|---------|
//! | Functions | free functions with no type parameters; `main` keeps the AST path's C-style `i32 @main()` |
//! | Types | `bool`, `byte`, `short`, `int`, `long`, `char` (returns may also be `void`) |
//! | Statements | block, expression, `let`/`const` (with initializer), `if`/`else`, `return` |
//! | Expressions | integer/bool literals, local variables, unary `-`/`!`/`~`, integer and boolean binary operators, assignment to a local |
//!
//! Anything outside the slice is rejected with an explicit `llvm TIR:` error;
//! the path never falls back to the AST lowering.
//!
//! Known limits of this slice (each is a `shortcut:` noted at its site):
//! `&&`/`||` evaluate both sides instead of short-circuiting, and unsigned
//! types use signed division/comparison semantics.
//!
//! # What this proves
//!
//! [`TirType`] primitives map onto the backend's LLVM types, TIR locals map
//! onto entry-block allocas, and TIR control flow (`if`/`return`) maps onto
//! the same basic-block shape the AST path emits. The differential test
//! `trc/tests/tir_llvm.rs` pins this by comparing each function's signature
//! and computational instruction multiset between both paths.

use std::collections::HashMap;

use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum};
use inkwell::values::{BasicValueEnum, FunctionValue, IntValue, PointerValue};
use inkwell::IntPredicate;

use crate::ast::{Literal, Operator, Type as AstType, UnOp};
use crate::tir::{NameId, TirExpr, TirFunction, TirProgram, TirStmt, TirType};

use super::LlvmBackend;

/// One TIR name binding: its entry-block slot and the LLVM type stored there.
#[derive(Clone, Copy)]
struct TirLocal<'ctx> {
    ptr: PointerValue<'ctx>,
    ty: BasicTypeEnum<'ctx>,
}

/// Lower a TIR program to LLVM IR text, verifying the emitted module.
///
/// This is the public entry point for the first TIR -> LLVM slice. It creates
/// its own inkwell context and a fresh [`LlvmBackend`], lowers every TIR
/// function, and verifies the module before printing it.
pub fn compile_tir_to_ir_text(program: &TirProgram) -> Result<String, String> {
    let context = inkwell::context::Context::create();
    let mut backend = LlvmBackend::new(&context, "titrate_tir");
    backend.compile_tir_program(program)?;
    Ok(backend.module.print_to_string().to_string())
}

impl<'ctx> LlvmBackend<'ctx> {
    /// Lower every function of `program` into the current module and verify it.
    pub(super) fn compile_tir_program(&mut self, program: &TirProgram) -> Result<(), String> {
        program
            .validate()
            .map_err(|error| format!("llvm TIR: invalid TIR program: {}", error))?;
        // The AST path declares natives before emitting bodies; division needs
        // `titrate_malloc` for its catchable divide-by-zero error.
        self.declare_natives();
        for function in &program.functions {
            self.compile_tir_function(program, function)?;
        }
        self.module
            .verify()
            .map_err(|error| format!("LLVM module verification failed:\n{}", error.to_string()))
    }

    fn compile_tir_function(
        &mut self,
        program: &TirProgram,
        function: &TirFunction,
    ) -> Result<FunctionValue<'ctx>, String> {
        let name = program
            .name(function.name)
            .ok_or_else(|| format!("llvm TIR: invalid function name id {}", function.name.as_u16()))?;
        if name.contains('.') {
            return Err(format!(
                "llvm TIR: methods ('{}') are not supported by the first TIR -> LLVM slice",
                name
            ));
        }
        if !function.type_params.is_empty() {
            return Err(format!(
                "llvm TIR: generic function '{}' is not supported by the first TIR -> LLVM slice",
                name
            ));
        }
        let is_main = name == "main";

        let param_types: Vec<BasicMetadataTypeEnum> = function
            .params
            .iter()
            .map(|param| {
                let ty = self.tir_llvm_type(program, &param.typ)?;
                Ok(ty.into())
            })
            .collect::<Result<_, String>>()?;

        // `main` keeps the AST path's C-style `i32 @main()` signature so the
        // two lowerings describe the same entry point.
        let return_type: Option<BasicTypeEnum> = if is_main {
            if !param_types.is_empty() {
                return Err(format!(
                    "llvm TIR: main takes {} parameters; the AST path's entry point takes none",
                    param_types.len()
                ));
            }
            Some(self.context.i32_type().into())
        } else {
            match &function.return_type {
                Some(ty) if tir_is_void(program, ty) => None,
                Some(ty) => Some(self.tir_llvm_type(program, ty)?),
                None => None,
            }
        };

        let fn_type = match return_type {
            Some(ret) => ret.fn_type(&param_types, false),
            None => self.context.void_type().fn_type(&param_types, false),
        };
        let fn_val = self.module.add_function(name, fn_type, None);
        if !is_main {
            // The AST path hides non-main functions from the linker.
            fn_val.set_linkage(inkwell::module::Linkage::Internal);
        }

        let entry = self.context.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);

        let mut locals: HashMap<NameId, TirLocal<'ctx>> = HashMap::new();
        for (index, param) in function.params.iter().enumerate() {
            let ty = self.tir_llvm_type(program, &param.typ)?;
            let raw = program.name(param.name).ok_or_else(|| {
                format!("llvm TIR: invalid parameter name id {}", param.name.as_u16())
            })?;
            let slot = self.build_entry_alloca(ty, raw)?;
            let incoming = fn_val
                .get_nth_param(index as u32)
                .ok_or_else(|| format!("llvm TIR: missing parameter {}", index))?;
            self.builder
                .build_store(slot, incoming)
                .map_err(|error| format!("llvm TIR: store parameter '{}' failed: {:?}", raw, error))?;
            locals.insert(param.name, TirLocal { ptr: slot, ty });
        }

        for statement in &function.body {
            self.compile_tir_stmt(program, statement, &mut locals)?;
        }

        // Mirror the AST path: an unterminated function ends with a default return.
        if self.current_block_terminator().is_none() {
            match return_type {
                Some(ty) => {
                    let zero = self.tir_zero_value(ty)?;
                    self.builder
                        .build_return(Some(&zero))
                        .map_err(|error| format!("llvm TIR: default return failed: {:?}", error))?;
                }
                None => {
                    self.builder
                        .build_return(None)
                        .map_err(|error| format!("llvm TIR: default void return failed: {:?}", error))?;
                }
            }
        }
        Ok(fn_val)
    }

    // ---- statements ---------------------------------------------------------

    fn compile_tir_stmt(
        &mut self,
        program: &TirProgram,
        statement: &TirStmt,
        locals: &mut HashMap<NameId, TirLocal<'ctx>>,
    ) -> Result<(), String> {
        match statement {
            TirStmt::Block(body) => {
                let saved = locals.clone();
                for statement in body {
                    self.compile_tir_stmt(program, statement, locals)?;
                }
                *locals = saved;
                Ok(())
            }
            TirStmt::Expr(expression) => {
                self.compile_tir_expr(program, expression, locals)?;
                Ok(())
            }
            TirStmt::Let { name, typ, init, .. } => {
                let value = init
                    .as_ref()
                    .map(|expression| self.compile_tir_expr(program, expression, locals))
                    .transpose()?;
                let ty = match (typ, &value) {
                    (Some(ty), _) => self.tir_llvm_type(program, ty)?,
                    (None, Some(value)) => value.get_type(),
                    (None, None) => {
                        return Err(
                            "llvm TIR: a let without a type or initializer is not supported"
                                .to_string(),
                        )
                    }
                };
                let raw = program
                    .name(*name)
                    .ok_or_else(|| format!("llvm TIR: invalid local name id {}", name.as_u16()))?;
                let slot = self.build_entry_alloca(ty, raw)?;
                if let Some(value) = value {
                    let value = self.cast_value_to_type(value, ty)?;
                    self.builder.build_store(slot, value).map_err(|error| {
                        format!("llvm TIR: store local '{}' failed: {:?}", raw, error)
                    })?;
                }
                locals.insert(*name, TirLocal { ptr: slot, ty });
                Ok(())
            }
            TirStmt::Return(value) => {
                self.compile_tir_return(program, value.as_ref(), locals)
            }
            TirStmt::If { cond, then_branch, else_branch, .. } => {
                self.compile_tir_if(program, cond, then_branch, else_branch.as_deref(), locals)
            }
            TirStmt::Break | TirStmt::Continue => Err(
                "llvm TIR: break/continue outside a loop are not supported by the first TIR -> LLVM slice"
                    .to_string(),
            ),
            TirStmt::While { .. } | TirStmt::For { .. } => Err(
                "llvm TIR: loops are not supported by the first TIR -> LLVM slice".to_string(),
            ),
        }
    }

    fn compile_tir_if(
        &mut self,
        program: &TirProgram,
        cond: &TirExpr,
        then_branch: &[TirStmt],
        else_branch: Option<&[TirStmt]>,
        locals: &mut HashMap<NameId, TirLocal<'ctx>>,
    ) -> Result<(), String> {
        let cond_value = self.compile_tir_expr(program, cond, locals)?;
        let cond = self.tir_value_as_bool(cond_value)?;
        let fn_val = self.current_tir_fn()?;

        let then_block = self.context.append_basic_block(fn_val, "tir.if.then");
        let end_block = self.context.append_basic_block(fn_val, "tir.if.end");
        let else_block = else_branch.map(|_| self.context.append_basic_block(fn_val, "tir.if.else"));

        self.builder
            .build_conditional_branch(cond, then_block, else_block.unwrap_or(end_block))
            .map_err(|error| format!("llvm TIR: conditional branch failed: {:?}", error))?;

        let saved = locals.clone();
        self.builder.position_at_end(then_block);
        for statement in then_branch {
            self.compile_tir_stmt(program, statement, locals)?;
        }
        if self.current_block_terminator().is_none() {
            self.builder
                .build_unconditional_branch(end_block)
                .map_err(|error| format!("llvm TIR: branch to if.end failed: {:?}", error))?;
        }
        *locals = saved.clone();

        if let (Some(else_block), Some(else_branch)) = (else_block, else_branch) {
            self.builder.position_at_end(else_block);
            for statement in else_branch {
                self.compile_tir_stmt(program, statement, locals)?;
            }
            if self.current_block_terminator().is_none() {
                self.builder
                    .build_unconditional_branch(end_block)
                    .map_err(|error| format!("llvm TIR: branch to if.end failed: {:?}", error))?;
            }
            *locals = saved;
        }

        self.builder.position_at_end(end_block);
        Ok(())
    }

    fn compile_tir_return(
        &mut self,
        program: &TirProgram,
        value: Option<&TirExpr>,
        locals: &mut HashMap<NameId, TirLocal<'ctx>>,
    ) -> Result<(), String> {
        let fn_val = self.current_tir_fn()?;
        match fn_val.get_type().get_return_type() {
            None => {
                // A value returned from a void function is still evaluated.
                if let Some(expression) = value {
                    self.compile_tir_expr(program, expression, locals)?;
                }
                self.builder
                    .build_return(None)
                    .map(|_| ())
                    .map_err(|error| format!("llvm TIR: void return failed: {:?}", error))
            }
            Some(return_ty) => {
                let value = match value {
                    Some(expression) => self.compile_tir_expr(program, expression, locals)?,
                    None => self.tir_zero_value(return_ty)?,
                };
                let value = self.cast_value_to_type(value, return_ty)?;
                self.builder
                    .build_return(Some(&value))
                    .map(|_| ())
                    .map_err(|error| format!("llvm TIR: return failed: {:?}", error))
            }
        }
    }

    // ---- expressions --------------------------------------------------------

    fn compile_tir_expr(
        &mut self,
        program: &TirProgram,
        expression: &TirExpr,
        locals: &mut HashMap<NameId, TirLocal<'ctx>>,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        match expression {
            TirExpr::Literal(literal, _) => self.compile_tir_literal(literal),
            TirExpr::Var(name, _) => {
                let local = locals.get(name).ok_or_else(|| {
                    format!(
                        "llvm TIR: unknown local '{}' (globals and fields are not in the first slice)",
                        program.name(*name).unwrap_or("<invalid name>")
                    )
                })?;
                self.builder
                    .build_load(local.ty, local.ptr, "tir.load")
                    .map_err(|error| format!("llvm TIR: load local failed: {:?}", error))
            }
            TirExpr::Unary { op, operand, .. } => {
                let value = self.compile_tir_expr(program, operand, locals)?;
                self.compile_tir_unary(op, value)
            }
            TirExpr::Binary { op, left, right, .. } => {
                self.compile_tir_binary(program, op, left, right, locals)
            }
            TirExpr::Assign { target, value, .. } => {
                let value = self.compile_tir_expr(program, value, locals)?;
                match target.as_ref() {
                    TirExpr::Var(name, _) => {
                        let local = *locals.get(name).ok_or_else(|| {
                            format!(
                                "llvm TIR: unknown local '{}' in assignment",
                                program.name(*name).unwrap_or("<invalid name>")
                            )
                        })?;
                        let value = self.cast_value_to_type(value, local.ty)?;
                        self.builder.build_store(local.ptr, value).map_err(|error| {
                            format!("llvm TIR: assignment store failed: {:?}", error)
                        })?;
                        Ok(value)
                    }
                    _ => Err(
                        "llvm TIR: only assignment to a local is supported by the first TIR -> LLVM slice"
                            .to_string(),
                    ),
                }
            }
            other => Err(format!(
                "llvm TIR: {} is not supported by the first TIR -> LLVM slice",
                tir_expr_kind(other)
            )),
        }
    }

    fn compile_tir_literal(&self, literal: &Literal) -> Result<BasicValueEnum<'ctx>, String> {
        match literal {
            Literal::Int(value) => {
                // No declared-type hint in TIR, so pick the smallest signed width
                // that holds the value; a wider target is extended by casting.
                let ty = if i32::try_from(*value).is_ok() {
                    self.context.i32_type()
                } else {
                    self.context.i64_type()
                };
                Ok(ty.const_int(*value as u64, *value < 0).into())
            }
            Literal::Bool(value) => {
                Ok(self.context.bool_type().const_int(u64::from(*value), false).into())
            }
            Literal::Char(value) => Ok(self.context.i32_type().const_int(*value as u64, false).into()),
            Literal::Float(value) => Ok(self.context.f64_type().const_float(*value).into()),
            Literal::String(_) | Literal::Null => Err(
                "llvm TIR: string/null literals are not supported by the first TIR -> LLVM slice"
                    .to_string(),
            ),
        }
    }

    fn compile_tir_unary(
        &mut self,
        op: &UnOp,
        value: BasicValueEnum<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        match op {
            UnOp::Neg => match value {
                BasicValueEnum::IntValue(int) => self
                    .builder
                    .build_int_neg(int, "tir.neg")
                    .map(|value| value.into())
                    .map_err(|error| format!("llvm TIR: negation failed: {:?}", error)),
                BasicValueEnum::FloatValue(float) => self
                    .builder
                    .build_float_neg(float, "tir.fneg")
                    .map(|value| value.into())
                    .map_err(|error| format!("llvm TIR: float negation failed: {:?}", error)),
                _ => Err("llvm TIR: cannot negate this value".to_string()),
            },
            UnOp::Not => {
                let cond = self.tir_value_as_bool(value)?;
                self.builder
                    .build_not(cond, "tir.not")
                    .map(|value| value.into())
                    .map_err(|error| format!("llvm TIR: logical not failed: {:?}", error))
            }
            UnOp::BitNot => match value {
                BasicValueEnum::IntValue(int) => self
                    .builder
                    .build_not(int, "tir.bitnot")
                    .map(|value| value.into())
                    .map_err(|error| format!("llvm TIR: bitwise not failed: {:?}", error)),
                _ => Err("llvm TIR: bitwise not needs an integer".to_string()),
            },
        }
    }

    fn compile_tir_binary(
        &mut self,
        program: &TirProgram,
        op: &Operator,
        left: &TirExpr,
        right: &TirExpr,
        locals: &mut HashMap<NameId, TirLocal<'ctx>>,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        if matches!(op, Operator::And | Operator::Or) {
            // shortcut: both sides are evaluated (no short-circuit blocks);
            // pure arithmetic makes this equivalent. Upgrade when a side can
            // have effects (calls, assignment, throw).
            let left_value = self.compile_tir_expr(program, left, locals)?;
            let left = self.tir_value_as_bool(left_value)?;
            let right_value = self.compile_tir_expr(program, right, locals)?;
            let right = self.tir_value_as_bool(right_value)?;
            return Ok(if *op == Operator::And {
                self.builder.build_and(left, right, "tir.and")
            } else {
                self.builder.build_or(left, right, "tir.or")
            }
            .map_err(|error| format!("llvm TIR: logical binary failed: {:?}", error))?
            .into());
        }

        let left = self.compile_tir_expr(program, left, locals)?;
        let right = self.compile_tir_expr(program, right, locals)?;
        let (left, right) = self.coerce_binary_operands(left, right)?;
        match (left, right) {
            (BasicValueEnum::IntValue(left), BasicValueEnum::IntValue(right)) => {
                // shortcut: signed semantics; unsigned TIR types are not yet
                // distinguished here. Upgrade with a TIR expression type query.
                let ty = AstType::simple("int");
                Ok(self
                    .compile_int_binary(op, left, right, &ty)?
                    .into())
            }
            _ => Err(
                "llvm TIR: only integer and boolean binary operands are supported by the first TIR -> LLVM slice"
                    .to_string(),
            ),
        }
    }

    // ---- helpers ------------------------------------------------------------

    fn current_tir_fn(&self) -> Result<FunctionValue<'ctx>, String> {
        self.builder
            .get_insert_block()
            .and_then(|block| block.get_parent())
            .ok_or_else(|| "llvm TIR: no function is being emitted".to_string())
    }

    fn current_block_terminator(&self) -> Option<inkwell::values::InstructionValue<'ctx>> {
        self.builder
            .get_insert_block()
            .and_then(|block| block.get_terminator())
    }

    /// Map a TIR type to the LLVM type this slice supports.
    fn tir_llvm_type(
        &self,
        program: &TirProgram,
        ty: &TirType,
    ) -> Result<BasicTypeEnum<'ctx>, String> {
        match ty {
            TirType::Named { name, params } if params.is_empty() => {
                let raw = program.name(*name).ok_or_else(|| {
                    format!("llvm TIR: invalid type name id {}", name.as_u16())
                })?;
                Ok(match raw {
                    "bool" => self.context.bool_type().into(),
                    "byte" => self.context.i8_type().into(),
                    "short" => self.context.i16_type().into(),
                    "int" | "char" => self.context.i32_type().into(),
                    "long" => self.context.i64_type().into(),
                    "float" => self.context.f32_type().into(),
                    "double" => self.context.f64_type().into(),
                    other => {
                        return Err(format!(
                            "llvm TIR: type '{}' is not supported by the first TIR -> LLVM slice",
                            other
                        ))
                    }
                })
            }
            _ => Err(
                "llvm TIR: only primitive scalar TIR types are supported by the first TIR -> LLVM slice"
                    .to_string(),
            ),
        }
    }

    /// Coerce an integer value to a branch condition (`i1`), comparing to zero
    /// when the value is a wider integer.
    fn tir_value_as_bool(&mut self, value: BasicValueEnum<'ctx>) -> Result<IntValue<'ctx>, String> {
        match value {
            BasicValueEnum::IntValue(int) if int.get_type() == self.context.bool_type() => Ok(int),
            BasicValueEnum::IntValue(int) => self
                .builder
                .build_int_compare(IntPredicate::NE, int, int.get_type().const_zero(), "tir.cond")
                .map_err(|error| format!("llvm TIR: boolean coercion failed: {:?}", error)),
            _ => Err(
                "llvm TIR: if conditions must be integers or booleans in the first slice".to_string(),
            ),
        }
    }

    /// A zero value of `ty`, used for default returns.
    fn tir_zero_value(&self, ty: BasicTypeEnum<'ctx>) -> Result<BasicValueEnum<'ctx>, String> {
        Ok(match ty {
            BasicTypeEnum::IntType(int) => int.const_zero().into(),
            BasicTypeEnum::FloatType(float) => float.const_zero().into(),
            BasicTypeEnum::PointerType(pointer) => pointer.const_null().into(),
            other => {
                return Err(format!(
                    "llvm TIR: cannot default-initialize {} in the first slice",
                    other.print_to_string()
                ))
            }
        })
    }
}

fn tir_is_void(program: &TirProgram, ty: &TirType) -> bool {
    matches!(
        ty,
        TirType::Named { name, params } if params.is_empty() && program.name(*name) == Some("void")
    )
}

fn tir_expr_kind(expression: &TirExpr) -> &'static str {
    match expression {
        TirExpr::Literal(..) => "literal",
        TirExpr::Var(..) => "variable",
        TirExpr::This(_) => "'this'",
        TirExpr::Unit(_) => "unit expression",
        TirExpr::Unary { .. } => "unary operator",
        TirExpr::Binary { .. } => "binary operator",
        TirExpr::Assign { .. } => "assignment",
        TirExpr::Cast { .. } => "cast",
        TirExpr::Is { .. } => "'is' expression",
        TirExpr::Ref { .. } => "reference",
        TirExpr::Call { .. } => "function call",
        TirExpr::Field { .. } => "field access",
        TirExpr::New { .. } => "object construction",
        TirExpr::Tuple { .. } => "tuple",
        TirExpr::Ternary { .. } => "ternary",
    }
}
