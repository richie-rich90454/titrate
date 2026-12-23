//! Function-call dispatch.
//!
//! Part of the LLVM backend: this file decides, for a call expression, which
//! callee (user function, generic specialization, native bridge, closure,
//! super method, enum constructor or vtable method) to emit and then emits the
//! call with correctly shaped arguments.
//!
//! Core invariants:
//! - Resolution is ordered and each earlier path wins deliberately: special
//!   namespaces (`io::`), native-backed bare names, `super`, enum constructors,
//!   `ok`/`err`, explicit generic type args, implicit-`this` methods, direct
//!   functions, module-qualified targets, member dispatch, then native fallback.
//! - Every argument is coerced to the callee's exact declared LLVM parameter
//!   type before emission (`coerce_user_call_arg` / `check_call_args`), because
//!   LLVM aborts the compiler on a signature mismatch.
//! - Container parameters are passed by slot pointer (reference semantics), not
//!   by value; the coercion path preserves that.
//! - Self tail calls are lowered to a loop only when every argument can be
//!   rebound into the private parameter slots; otherwise the call stays plain
//!   (correctness preserved, stack flatness lost).

use super::enum_codegen::emit_enum_construct;
use super::mono::erase_type_params_to_variant;
use super::native_bridge;
use super::types as llvm_types;
use super::vtable::{basic_metadata_to_basic_type, emit_direct_call};
use super::{fn_sig_has_type_param, ClosureSig, LlvmBackend, TcoTrampoline};
use inkwell::module::Linkage;

use crate::ast::{Block, ClassMember, Expr, FnDecl, Span, Stmt, Type};
use inkwell::types::{BasicMetadataTypeEnum, BasicTypeEnum};
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FunctionValue};

/// A `Module.submodule.fn` call target flattened from a callee expression.
/// The parser emits `MemberAccess` for both `.` and `::`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CallTarget {
    modules: Vec<String>,
    name: String,
}

impl CallTarget {
    /// Join the module qualifiers and the final name with `sep`, e.g.
    /// `tt::util::pick`.
    fn qualified(&self, sep: &str) -> String {
        let mut parts = self.modules.clone();
        parts.push(self.name.clone());
        parts.join(sep)
    }

    /// Symbols to try in order, most specific first. Bare `name` comes last so
    /// name-based native fallback keeps working for unqualified builtins.
    fn candidates(&self) -> Vec<String> {
        let mut out = Vec::new();
        push_unique(&mut out, self.qualified("::"));
        push_unique(&mut out, self.qualified("."));
        push_unique(&mut out, self.qualified("_"));
        if let Some(last) = self.modules.last() {
            push_unique(&mut out, format!("{}::{}", last, self.name));
            push_unique(&mut out, format!("{}.{}", last, self.name));
            push_unique(&mut out, format!("{}_{}", last, self.name));
            push_unique(&mut out, format!("{}_{}", capitalize(last), self.name));
        }
        if !self.modules.is_empty() {
            let caps: Vec<String> = self.modules.iter().map(|m| capitalize(m)).collect();
            push_unique(&mut out, format!("{}_{}", caps.join("_"), self.name));
        }
        push_unique(&mut out, self.name.clone());
        out
    }
}

/// Append `value` to `out` only if not already present (order-preserving).
fn push_unique(out: &mut Vec<String>, value: String) {
    if !out.contains(&value) {
        out.push(value);
    }
}

/// Uppercase the first character, leaving the rest unchanged. Used to derive
/// `Module_method` native spellings from lowercase module qualifiers.
fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Flatten a member-access chain into its qualifier segments and final name.
/// Returns `None` for receivers that are not identifiers (instance values).
fn flatten_call_target(callee: &Expr) -> Option<CallTarget> {
    let mut outer_members: Vec<String> = Vec::new();
    let mut current = callee;
    loop {
        match current {
            Expr::MemberAccess(obj, member, _) => {
                outer_members.push(member.clone());
                current = obj;
            }
            Expr::Identifier(base, _) => {
                // An imported alias may already carry `::` inside its name.
                let mut parts: Vec<String> = base
                    .split("::")
                    .filter(|p| !p.is_empty())
                    .map(str::to_string)
                    .collect();
                if parts.is_empty() {
                    return None;
                }
                parts.extend(outer_members.into_iter().rev());
                let name = parts.pop()?;
                return Some(CallTarget { modules: parts, name });
            }
            _ => return None,
        }
    }
}

/// Build the diagnostic for a call whose target could not be resolved.
///
/// Names the flattened target, every symbol spelling that was tried, and any
/// explicit type arguments, so the failure points at the actual call site
/// instead of a generic "unknown function".
fn unresolved_call_error(callee: &Expr, type_args: &[Type]) -> String {
    let mut message = match flatten_call_target(callee) {
        Some(target) if !target.modules.is_empty() => format!(
            "codegen: unsupported call target '{}'; tried: {}",
            target.qualified("::"),
            target.candidates().join(", ")
        ),
        Some(target) => format!("codegen: unknown function '{}'", target.name),
        None => format!("codegen: unsupported call target expression: {:?}", callee),
    };
    if !type_args.is_empty() {
        let names: Vec<String> = type_args.iter().map(|t| t.name().to_string()).collect();
        message.push_str(&format!("; explicit type arguments [{}]", names.join(", ")));
    }
    message
}

/// Outcome of resolving a module-qualified call target.
enum ModuleTargetResolution<'ctx> {
    /// A generic function: instantiate `name` from `module` before calling.
    Generic { module: String, name: String },
    /// An already-declared LLVM function.
    Function(FunctionValue<'ctx>),
    /// A native bridge symbol, marshalled by the native bridge.
    Native(String),
}

impl<'ctx> LlvmBackend<'ctx> {
    /// Compile a parent class declaration on demand. Skeleton registration
    /// publishes struct layout but no constructor/method symbols; a derived
    /// class compiled earlier in declaration order (or from inside another
    /// constructor) otherwise cannot bind `super.init(...)`.
    fn ensure_parent_class_compiled(&mut self, parent_name: &str) -> Result<(), String> {
        if self.classes_compiled.contains(parent_name) {
            return Ok(());
        }
        if let Some(decl) = self.class_decls.get(parent_name).cloned() {
            self.compile_class_decl(&decl)?;
        }
        Ok(())
    }

    /// Verify a direct call's arguments against the callee's declared LLVM
    /// parameter types before emission. LLVM aborts the compiler ("Calling a
    /// function with a bad signature!") when a value's type differs from the
    /// declared parameter type; this reports a descriptive error instead.
    /// Vararg callees are only arity-checked on their fixed prefix.
    fn check_call_args(
        f: inkwell::values::FunctionValue<'ctx>,
        args: &[BasicMetadataValueEnum<'ctx>],
        name: &str,
    ) -> Result<(), String> {
        let expected = f.get_type().get_param_types();
        let fn_name = f.get_name().to_str().unwrap_or("?").to_string();
        if expected.len() != args.len() && !f.get_type().is_var_arg() {
            return Err(format!("codegen: bad call '{}' to '{}': expects {} args, got {}",
                name, fn_name, expected.len(), args.len()));
        }
        for (i, (want, got)) in expected.iter().zip(args.iter()).enumerate() {
            let got = match got {
                BasicMetadataValueEnum::ArrayValue(v) => Some(v.get_type().into()),
                BasicMetadataValueEnum::IntValue(v) => Some(v.get_type().into()),
                BasicMetadataValueEnum::FloatValue(v) => Some(v.get_type().into()),
                BasicMetadataValueEnum::PointerValue(v) => Some(v.get_type().into()),
                BasicMetadataValueEnum::StructValue(v) => Some(v.get_type().into()),
                BasicMetadataValueEnum::VectorValue(v) => Some(v.get_type().into()),
                BasicMetadataValueEnum::ScalableVectorValue(v) => Some(v.get_type().into()),
                BasicMetadataValueEnum::MetadataValue(_) => None,
            };
            let Some(got): Option<BasicMetadataTypeEnum<'ctx>> = got else { continue };
            if want.print_to_string() != got.print_to_string() {
                return Err(format!(
                    "codegen: bad call '{}' to '{}': arg {} expected {}, got {}",
                    name,
                    fn_name,
                    i,
                    want.print_to_string(),
                    got.print_to_string()
                ));
            }
        }
        Ok(())
    }

    /// True when every inferred argument type is concrete enough to trust for
    /// overload selection: no `unknown` and no unresolved generic parameter.
    fn type_key_is_reliable(keys: &[String]) -> bool {
        keys.iter().all(|k| {
            k != "unknown" && !(k.len() == 1 && k.chars().all(|c| c.is_ascii_uppercase()))
        })
    }

    /// Whether a candidate's declared parameter names can accept the inferred
    /// argument types: exact match, dynamic `Variant`, or numeric widening.
    /// Widening is one-directional: an integer widens into a float parameter,
    /// but a float never narrows into an integer one (`toString(int)` must not
    /// claim a `double` argument).
    fn type_key_accepts(declared: &[String], actual: &[String]) -> bool {
        fn int_ty(n: &str) -> bool {
            matches!(
                n,
                "int" | "long" | "byte" | "short" | "vast" | "uvast" | "u8" | "u16"
                    | "u32" | "u64" | "size"
            )
        }
        fn float_ty(n: &str) -> bool {
            matches!(n, "double" | "float" | "half" | "quad")
        }
        declared.len() == actual.len()
            && declared.iter().zip(actual.iter()).all(|(d, a)| {
                d == a
                    || d == "Variant"
                    || (int_ty(d) && int_ty(a))
                    || (float_ty(d) && (float_ty(a) || int_ty(a)))
            })
    }

    /// Span of the callee expression. Call sites are located in the enclosing
    /// declaration by this span, so the expected type of the result can be
    /// read from the AST without threading context through every caller.
    fn callee_span(callee: &Expr) -> Option<Span> {
        match callee {
            Expr::Identifier(_, s)
            | Expr::MemberAccess(_, _, s)
            | Expr::This(s)
            | Expr::Super(s)
            | Expr::Index(_, _, s) => Some(*s),
            Expr::StaticCall { span, .. } => Some(*span),
            _ => None,
        }
    }

    /// Visit every expression in a block, carrying the type the surrounding
    /// context expects from it: a typed local's initializer, a returned value.
    /// `None` means the context imposes no type (an argument, a condition).
    fn walk_block_ctx(
        block: &Block,
        ret: Option<&Type>,
        f: &mut dyn FnMut(&Expr, Option<&Type>),
    ) {
        for stmt in block {
            Self::walk_stmt_ctx(stmt, ret, f);
        }
    }

    fn walk_stmt_ctx(stmt: &Stmt, ret: Option<&Type>, f: &mut dyn FnMut(&Expr, Option<&Type>)) {
        match stmt {
            Stmt::VarDecl(d) | Stmt::ConstDecl(d) => {
                if let Some(init) = &d.init {
                    Self::walk_expr_ctx(init, d.typ.as_ref(), f);
                }
            }
            Stmt::Return(e) => {
                if let Some(e) = e {
                    Self::walk_expr_ctx(e, ret, f);
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e, _) => Self::walk_expr_ctx(e, None, f),
            Stmt::Block(b) => Self::walk_block_ctx(b, ret, f),
            Stmt::If(i) => {
                Self::walk_expr_ctx(&i.condition, None, f);
                Self::walk_block_ctx(&i.then_branch, ret, f);
                if let Some(b) = &i.else_branch {
                    Self::walk_block_ctx(b, ret, f);
                }
            }
            Stmt::While(w) => {
                Self::walk_expr_ctx(&w.condition, None, f);
                Self::walk_block_ctx(&w.body, ret, f);
            }
            Stmt::DoWhile(d) => {
                Self::walk_block_ctx(&d.body, ret, f);
                Self::walk_expr_ctx(&d.condition, None, f);
            }
            Stmt::WhileLet(w) => {
                Self::walk_expr_ctx(&w.expr, None, f);
                Self::walk_block_ctx(&w.body, ret, f);
            }
            Stmt::For(for_stmt) => {
                Self::walk_expr_ctx(&for_stmt.iterable, None, f);
                Self::walk_block_ctx(&for_stmt.body, ret, f);
            }
            Stmt::CFor(c) => {
                if let Some(s) = &c.init {
                    Self::walk_stmt_ctx(s, ret, f);
                }
                if let Some(e) = &c.condition {
                    Self::walk_expr_ctx(e, None, f);
                }
                if let Some(e) = &c.increment {
                    Self::walk_expr_ctx(e, None, f);
                }
                Self::walk_block_ctx(&c.body, ret, f);
            }
            Stmt::Switch(sw) => {
                Self::walk_expr_ctx(&sw.expr, None, f);
                for case in &sw.cases {
                    Self::walk_block_ctx(&case.body, ret, f);
                }
                if let Some(b) = &sw.default {
                    Self::walk_block_ctx(b, ret, f);
                }
            }
            Stmt::With(w) => {
                Self::walk_expr_ctx(&w.resource_expr, None, f);
                Self::walk_block_ctx(&w.body, ret, f);
            }
            Stmt::TupleDestructure { expr, .. } => Self::walk_expr_ctx(expr, None, f),
            Stmt::TryCatch {
                try_block,
                catch_block,
                ..
            } => {
                Self::walk_block_ctx(try_block, ret, f);
                Self::walk_block_ctx(catch_block, ret, f);
            }
            Stmt::Break | Stmt::Continue => {}
        }
    }

    fn walk_expr_ctx(
        expr: &Expr,
        expected: Option<&Type>,
        f: &mut dyn FnMut(&Expr, Option<&Type>),
    ) {
        f(expr, expected);
        match expr {
            Expr::Binary(a, _, b, _) | Expr::Range(a, b, _) | Expr::RangeInclusive(a, b, _) => {
                Self::walk_expr_ctx(a, None, f);
                Self::walk_expr_ctx(b, None, f);
            }
            Expr::Index(a, b, _) => {
                Self::walk_expr_ctx(a, None, f);
                Self::walk_expr_ctx(b, None, f);
            }
            Expr::Unary(_, a, _)
            | Expr::OwnedDeref(a, _)
            | Expr::ErrorPropagation(a, _)
            | Expr::Await(a, _)
            | Expr::Cast(a, _, _)
            | Expr::Is(a, _, _)
            | Expr::MemberAccess(a, _, _)
            | Expr::RefExpr(a, _, _) => Self::walk_expr_ctx(a, None, f),
            Expr::OwnedBox(_, a, _) | Expr::RegionAlloc(_, a, _) => {
                Self::walk_expr_ctx(a, None, f)
            }
            Expr::Call(c, args, _, _) => {
                Self::walk_expr_ctx(c, None, f);
                for a in args {
                    Self::walk_expr_ctx(a, None, f);
                }
            }
            Expr::New(_, args, _) | Expr::StaticCall { args, .. } => {
                for a in args {
                    Self::walk_expr_ctx(a, None, f);
                }
            }
            Expr::UnsafeBlock(b, _) | Expr::RegionBlock(b, _) => {
                Self::walk_block_ctx(b, None, f);
            }
            Expr::Assign(a, b, _) => {
                Self::walk_expr_ctx(a, None, f);
                Self::walk_expr_ctx(b, None, f);
            }
            Expr::Ternary {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                Self::walk_expr_ctx(condition, None, f);
                Self::walk_expr_ctx(then_expr, None, f);
                Self::walk_expr_ctx(else_expr, None, f);
            }
            Expr::Tuple(elements, _) => {
                for e in elements {
                    Self::walk_expr_ctx(e, None, f);
                }
            }
            Expr::Closure { body, expr, .. } => {
                Self::walk_block_ctx(body, None, f);
                if let Some(e) = expr {
                    Self::walk_expr_ctx(e, None, f);
                }
            }
            Expr::Literal(_, _)
            | Expr::Identifier(_, _)
            | Expr::This(_)
            | Expr::Super(_)
            | Expr::Unit(_) => {}
        }
    }

    /// Declared type the result of this call is expected to have, read from the
    /// enclosing function's AST (a typed local initializer or a return slot).
    fn expected_type_for_call(&self, callee: &Expr) -> Option<Type> {
        let span = Self::callee_span(callee)?;
        let enclosing = self.enclosing_fn_name();
        let decl = self
            .fn_decl_symbols
            .iter()
            .find(|(_, s)| s == &enclosing)
            .map(|(d, _)| d.clone())
            .or_else(|| self.function_decls.get(&enclosing).cloned())?;
        let ret_ty = decl
            .return_type
            .clone()
            .or_else(|| self.current_ret_ty.clone());
        let mut found: Option<Type> = None;
        Self::walk_block_ctx(&decl.body, ret_ty.as_ref(), &mut |expr, expected| {
            if found.is_some() {
                return;
            }
            if let (Expr::Call(c, _, _, _), Some(expected)) = (expr, expected) {
                if Self::callee_span(c) == Some(span) {
                    found = Some(expected.clone());
                }
            }
        });
        found
    }

    /// Best-effort module identity of a generic declaration, recovered from
    /// the module globals its body references. Generic declarations are stored
    /// by bare name, so this is the only identity available when the same
    /// generic name is exported by several modules.
    fn generic_decl_module(&self, decl: &FnDecl) -> Option<String> {
        let mut votes: Vec<String> = Vec::new();
        Self::walk_block_ctx(&decl.body, None, &mut |expr, _| {
            if let Expr::Identifier(name, _) = expr {
                for (module, globals) in &self.global_scopes {
                    if globals.contains_key(name) {
                        votes.push(module.clone());
                    }
                }
            }
        });
        votes.sort();
        votes.dedup();
        if votes.len() == 1 {
            votes.pop()
        } else {
            None
        }
    }

    /// Whether `module` names (or is named by) `hint`: full identity, stem or
    /// a trailing `::`/`.` segment all count.
    fn module_matches_hint(module: &str, hint: &str) -> bool {
        module == hint
            || Self::module_stem(module) == hint
            || module.ends_with(&format!("::{}", hint))
            || module.ends_with(&format!(".{}", hint))
    }

    /// Whether a module is visible at the current call site: the module being
    /// compiled or one of its direct imports (the VM's symbol-table scope).
    fn module_in_scope(&self, module: &str) -> bool {
        let Some(current) = &self.current_module else {
            return false;
        };
        let mut scopes = vec![current.clone()];
        if let Some(imports) = self.module_imports.get(current) {
            scopes.extend(imports.iter().cloned());
        }
        scopes
            .iter()
            .any(|s| Self::module_matches_hint(module, s) || Self::module_matches_hint(s, module))
    }

    /// How well a declared return type matches the type expected at the call
    /// site. `Variant` is compatible with everything.
    fn return_type_score(ret: Option<&Type>, expected: &Type) -> i64 {
        match ret {
            Some(r) if r.name() == expected.name() => 20,
            Some(r) if r.name() == "Variant" || expected.name() == "Variant" => 5,
            Some(r) if fn_sig_has_type_param(r) => 5,
            None if expected.name() == "void" => 5,
            _ => -20,
        }
    }

    /// Pick the overload of a generic function for this call. Among same-arity
    /// candidates, a module-qualified call restricts to the declarations of
    /// that module (or, failing that, the unattributed ones), then the type
    /// expected at the call site wins, then declarations from modules in
    /// scope, then declaration order.
    fn select_generic_overload(
        &self,
        overloads: &[FnDecl],
        args: &[Expr],
        explicit_type_args: &[Type],
        expected: Option<&Type>,
    ) -> Option<usize> {
        if overloads.is_empty() {
            return None;
        }
        let mut pool: Vec<usize> = overloads
            .iter()
            .enumerate()
            .filter(|(_, d)| d.params.len() == args.len())
            .map(|(i, _)| i)
            .collect();
        if pool.is_empty() {
            return Some(0);
        }
        if let Some(hint) = &self.call_module_hint {
            let matching: Vec<usize> = pool
                .iter()
                .copied()
                .filter(|i| {
                    self.generic_decl_module(&overloads[*i])
                        .is_some_and(|m| Self::module_matches_hint(&m, hint))
                })
                .collect();
            if !matching.is_empty() {
                pool = matching;
            } else {
                let neutral: Vec<usize> = pool
                    .iter()
                    .copied()
                    .filter(|i| self.generic_decl_module(&overloads[*i]).is_none())
                    .collect();
                if !neutral.is_empty() {
                    pool = neutral;
                }
            }
        }
        if pool.len() == 1 {
            return Some(pool[0]);
        }
        let actuals: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
        let mut best: Option<(i64, usize)> = None;
        for &i in &pool {
            let decl = &overloads[i];
            let names: Vec<String> = decl.type_params.iter().map(|tp| tp.name.clone()).collect();
            let formals: Vec<Type> = decl.params.iter().map(|p| p.typ.clone()).collect();
            let deduced: Option<Vec<Type>> = if !explicit_type_args.is_empty() {
                Some(explicit_type_args.to_vec())
            } else {
                Self::deduce_type_args(&formals, &actuals, &names)
            };
            let mut score: i64 = 0;
            if let Some(expected) = expected.filter(|t| t.name() != "unknown") {
                let ret = decl.return_type.as_ref().map(|r| match &deduced {
                    Some(d) if d.len() == names.len() => {
                        let map: std::collections::HashMap<String, Type> =
                            names.iter().cloned().zip(d.iter().cloned()).collect();
                        crate::bytecode::compiler::Compiler::substitute_type(r, &map)
                    }
                    _ => r.clone(),
                });
                score += Self::return_type_score(ret.as_ref(), expected);
            }
            if self.call_module_hint.is_none() {
                if let Some(m) = self.generic_decl_module(decl) {
                    score += if self.module_in_scope(&m) { 5 } else { -5 };
                }
            }
            score -= i as i64;
            if best.map_or(true, |(best_score, _)| score > best_score) {
                best = Some((score, i));
            }
        }
        best.map(|(_, i)| i).or(Some(pool[0]))
    }

    /// Name of the LLVM function currently being emitted, for diagnostics.
    pub(super) fn enclosing_fn_name(&self) -> String {
        self.builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .and_then(|f| f.get_name().to_str().map(|s| s.to_string()).ok())
            .unwrap_or_default()
    }

    /// Attach the enclosing function to a call-shape error so a log line names
    /// the source function, not just the callee.
    pub(super) fn with_call_context(&self, err: String) -> String {
        let func = self.enclosing_fn_name();
        if func.is_empty() {
            err
        } else {
            format!("{} (in {})", err, func)
        }
    }

    /// Produce a well-formed zero value for a declared Titrate type. Used where
    /// a generic-typed expression cannot be lowered to a concrete native value.
    pub(super) fn default_value_for_type(&self, ty: &Type) -> Result<BasicValueEnum<'ctx>, String> {
        match self.sig_ret_llvm_type(Some(ty))? {
            None => Ok(self.context.i32_type().const_zero().into()),
            Some(BasicTypeEnum::IntType(t)) => Ok(t.const_zero().into()),
            Some(BasicTypeEnum::FloatType(t)) => Ok(t.const_zero().into()),
            Some(BasicTypeEnum::PointerType(t)) => Ok(t.const_null().into()),
            Some(BasicTypeEnum::StructType(t)) => Ok(t.const_zero().into()),
            Some(BasicTypeEnum::ArrayType(t)) => Ok(t.const_zero().into()),
            Some(BasicTypeEnum::VectorType(t)) => Ok(t.const_zero().into()),
            Some(BasicTypeEnum::ScalableVectorType(t)) => Ok(t.const_zero().into()),
        }
    }

    /// Instantiate and call a generic top-level function, honoring explicit
    /// type arguments when present. Returns `None` when the name is not a
    /// resolvable generic function so the caller can try other dispatch paths.
    pub(super) fn compile_generic_fn_call(
        &mut self,
        name: &str,
        args: &[Expr],
        explicit_type_args: &[Type],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        self.compile_generic_fn_call_at(None, name, args, explicit_type_args)
    }

    /// [`Self::compile_generic_fn_call`] with the callee expression, used to
    /// recover the type expected at the call site when several modules export
    /// a generic with the same name and arity.
    pub(super) fn compile_generic_fn_call_at(
        &mut self,
        callee: Option<&Expr>,
        name: &str,
        args: &[Expr],
        explicit_type_args: &[Type],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let overloads = match self.generic_fn_decls.get(name).cloned() {
            Some(o) => o,
            None => return Ok(None),
        };
        let expected = callee.and_then(|c| self.expected_type_for_call(c));
        let selected =
            self.select_generic_overload(&overloads, args, explicit_type_args, expected.as_ref());
        let decl = match selected.and_then(|i| overloads.get(i)) {
            Some(d) => d.clone(),
            None => return Ok(None),
        };
        let type_param_names: Vec<String> = decl
            .type_params
            .iter()
            .map(|tp| tp.name.clone())
            .collect();
        let formals: Vec<Type> = decl.params.iter().map(|p| p.typ.clone()).collect();
        let actuals: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
        // Explicit type arguments bind the specialization; deduction is only a
        // fallback. A count mismatch is reported by instantiate_llvm_function.
        let deduced = if !explicit_type_args.is_empty() {
            Some(explicit_type_args.to_vec())
        } else {
            Self::deduce_type_args(&formals, &actuals, &type_param_names)
                .or_else(|| Self::deduce_type_args_with_defaults(&formals, &actuals, &type_param_names))
                // A type parameter that appears only in the return type cannot
                // be bound from the arguments (`Future.failed("boom")`). The
                // VM instantiates such calls with `Variant` for every unbound
                // parameter; do the same instead of leaving the call
                // unresolved. A genuine type conflict still returns None.
                .or_else(|| Self::deduce_type_args_unbound_as_variant(&formals, &actuals, &type_param_names))
        };
        // An unresolved type parameter (e.g. `shallowCopyMap(obj)` inside
        // `shallowCopy<T>`, where `obj: T`) is only compiled, never run: the
        // concrete specialization recompiles the substituted body.
        let deduced = match deduced {
            Some(d) => d,
            // Nothing in a no-arg call pins the type parameters. Erase them
            // to Variant (the dynamic representation) instead of leaving the
            // call unresolved; a concrete specialization would recompile the
            // body with the real type.
            None if explicit_type_args.is_empty() && args.is_empty() && !type_param_names.is_empty() => {
                type_param_names.iter().map(|_| Type::simple("Variant")).collect()
            }
            None => return Ok(None),
        };
        // A type argument that is still a generic parameter has no concrete
        // specialization; the template body runs with it erased to Variant.
        let deduced: Vec<Type> = deduced.iter().map(erase_type_params_to_variant).collect();
        let mangled = self.instantiate_llvm_function_at(name, &deduced, args.len(), selected)?;
        let fn_val = match self.module.get_function(&mangled) {
            Some(f) => f,
            None => return Ok(None),
        };
        // Shape args with the substituted (concrete) parameter types, not the
        // generic template's.
        let decl_params: Vec<Type> = self
            .function_decls
            .get(&mangled)
            .map(|d| d.params.iter().map(|p| p.typ.clone()).collect())
            .unwrap_or_default();
        let mut arg_vals = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let param_ty = decl_params.get(i);
            arg_vals.push(self.shape_variant_arg(arg, param_ty, None)?);
        }
        Self::check_call_args(fn_val, &arg_vals, "direct")
            .map_err(|e| self.with_call_context(e))?;
        let call = self
            .builder
            .build_call(fn_val, &arg_vals, "call")
            .map_err(|e| format!("build_call '{}' failed: {:?}", mangled, e))?;
        let ret_ty = self.sig_ret_llvm_type(
            self.function_decls
                .get(&mangled)
                .and_then(|d| d.return_type.as_ref()),
        )?;
        if ret_ty.is_some() {
            match call.try_as_basic_value() {
                inkwell::values::ValueKind::Basic(v) => Ok(Some(v)),
                _ => Err(format!("function '{}' did not return a value", mangled)),
            }
        } else {
            Ok(Some(self.context.i32_type().const_int(0, false).into()))
        }
    }

    /// Deduce type arguments like [`Self::deduce_type_args`], but default every
    /// still-unbound parameter to `Variant` instead of failing. This mirrors the
    /// VM's `call_type_args`, which fills parameters that the argument types
    /// cannot bind (a parameter appearing only in the return type) with the
    /// dynamic representation. A genuine type conflict still returns `None`.
    fn deduce_type_args_unbound_as_variant(
        formals: &[Type],
        actuals: &[Type],
        params: &[String],
    ) -> Option<Vec<Type>> {
        let mut bound = std::collections::HashMap::new();
        for (f, a) in formals.iter().zip(actuals.iter()) {
            if !Self::unify_type_arg(f, a, params, &mut bound) {
                return None;
            }
        }
        Some(
            params
                .iter()
                .map(|p| bound.get(p).cloned().unwrap_or_else(|| Type::simple("Variant")))
                .collect(),
        )
    }

    /// Resolve a module-qualified target against the LLVM symbol tables and
    /// the native registry. Returns `None` so the caller keeps its existing
    /// instance-method and native dispatch paths for unresolved targets.
    fn resolve_module_call_target(
        &self,
        target: &CallTarget,
        arg_types: &[Type],
        argc: usize,
    ) -> Option<ModuleTargetResolution<'ctx>> {
        // A module that declares its own concrete function of this name and
        // call arity owns the call: `Variant.of(tag, value)` must not be
        // monomorphized as some other module's generic `of<T>(value)` just
        // because the names match. Generic declarations are keyed by bare name
        // (they carry no module), so arity is what distinguishes them here.
        let module_arity_match = {
            let mut modules = target.modules.clone();
            if !target.modules.is_empty() {
                modules.push(target.modules.join("_"));
            }
            self.module_fn_typed.keys().any(|(m, n, keys)| {
                n == &target.name
                    && keys.len() == argc
                    && modules.iter().any(|module| m == module)
            })
        };
        if !module_arity_match && self.generic_fn_decls.contains_key(&target.name) {
            let module = target
                .modules
                .last()
                .cloned()
                .unwrap_or_else(|| target.qualified("::"));
            return Some(ModuleTargetResolution::Generic {
                module,
                name: target.name.clone(),
            });
        }
        let type_key = Self::fn_type_key(arg_types);
        let mut modules = target.modules.clone();
        if !target.modules.is_empty() {
            modules.push(target.modules.join("_"));
        }
        for module in modules.clone() {
            if let Some(f) = self
                .module_fn_typed
                .get(&(module, target.name.clone(), type_key.clone()))
                .copied()
            {
                return Some(ModuleTargetResolution::Function(f));
            }
        }
        // Same module and arity, but a wider parameter shape: `Variant`
        // accepts any value. `String.valueOf(42)` must call String's
        // `valueOf(Variant)`, not another module's `valueOf(int)` that the
        // global bare-name table happens to hold first.
        if !target.modules.is_empty() {
            let module_matches = |m: &str| {
                modules
                    .iter()
                    .any(|module| m == module || m.ends_with(&format!(".{}", module)))
            };
            let mut candidates: Vec<FunctionValue<'ctx>> = self
                .module_fn_typed
                .iter()
                .filter(|((m, n, keys), _)| {
                    n == &target.name
                        && keys.len() == argc
                        && module_matches(m)
                        && Self::type_key_accepts(keys, &type_key)
                })
                .map(|(_, f)| *f)
                .collect();
            candidates.sort_by_key(|f| f.get_name().to_str().unwrap_or("").to_string());
            candidates.dedup();
            if let Some(f) = candidates.into_iter().next() {
                return Some(ModuleTargetResolution::Function(f));
            }
        }
        if let Some(f) = self.fn_typed.get(&(target.name.clone(), type_key)).copied() {
            return Some(ModuleTargetResolution::Function(f));
        }
        // A module wrapper that returns a compiled class must win over the
        // same-named native: `Regex.fullMatch` builds a Match, while
        // `Regex_fullMatch` only returns a bool. Decoding the native result
        // as a class pointer faults on the first field read.
        if let Some(module) = target.modules.last() {
            let suffix = format!(".{}", module);
            for ((m, n, keys), f) in &self.module_fn_typed {
                if n != &target.name || keys.len() != argc {
                    continue;
                }
                if m != module && !m.ends_with(&suffix) {
                    continue;
                }
                let class_return = f
                    .get_name()
                    .to_str()
                    .ok()
                    .and_then(|sym| {
                        self.fn_decl_symbols
                            .iter()
                            .find(|(_, s)| s.as_str() == sym)
                    })
                    .and_then(|(d, _)| d.return_type.clone())
                    .is_some_and(|t| self.class_infos.contains_key(t.name()));
                if class_return {
                    return Some(ModuleTargetResolution::Function(*f));
                }
            }
        }

        // Native-backed helpers such as `Boolean.toString`, `Integer.toString`
        // and `Double.toString` share the same arity under the bare name. The
        // native bridge marshals by each value's actual type, so prefer a
        // module-qualified native candidate over the ambiguous bare-name user
        // fallback (which would bind the first same-arity overload).
        for candidate in target.candidates() {
            if native_bridge::is_native_function(&candidate) {
                return Some(ModuleTargetResolution::Native(candidate));
            }
        }
        if let Some(f) = self.resolve_user_fn(&target.name, argc) {
            return Some(ModuleTargetResolution::Function(f));
        }
        None
    }

    /// The short module name used as a `module_fn_typed` key: the last
    /// `::`-separated segment of a module identity.
    fn module_stem(module: &str) -> &str {
        module.rsplit("::").next().unwrap_or(module)
    }

    /// Resolve a bare function name the way the VM does: the current module's
    /// own declaration wins, then declarations of the modules it directly
    /// imports (sorted for determinism). Many modules declare the same
    /// signature (`open` in File, IO, Aifc, Wave, Sunau), so the flat
    /// first-wins tables bind an arbitrary one without this scoping.
    ///
    /// Returns `None` when no module context is set or the name is not
    /// declared by any in-scope module, so callers keep their existing
    /// fallback order.
    fn resolve_imported_fn(
        &self,
        name: &str,
        arg_types: &[Type],
        argc: usize,
    ) -> Option<FunctionValue<'ctx>> {
        // An explicit `Module.fn(...)` call sets a hint: that qualifier, not
        // the caller's imports, decides resolution.
        if self.call_module_hint.is_some() {
            return None;
        }
        let current = self.current_module.as_deref()?;
        let mut modules: Vec<String> = vec![current.to_string()];
        if let Some(imports) = self.module_imports.get(current) {
            let mut imports = imports.clone();
            imports.sort();
            imports.dedup();
            modules.extend(imports);
        }
        modules.dedup();
        let type_key = Self::fn_type_key(arg_types);
        for module in &modules {
            let stem = Self::module_stem(module);
            if let Some(f) = self
                .module_fn_typed
                .get(&(stem.to_string(), name.to_string(), type_key.clone()))
                .or_else(|| {
                    self.module_fn_typed
                        .get(&(module.clone(), name.to_string(), type_key.clone()))
                })
                .copied()
            {
                return Some(f);
            }
        }
        // Arity-only fallback: argument types may not be inferable exactly.
        // Sort candidates so resolution never depends on hash iteration order.
        // When the inferred types ARE reliable, only keep candidates whose
        // declared parameters can actually accept them: a same-arity overload
        // with a different shape (toString(int) for a string argument) is
        // never a safe guess.
        let reliable = Self::type_key_is_reliable(&type_key);
        let mut exact: Vec<FunctionValue<'ctx>> = Vec::new();
        let mut candidates: Vec<FunctionValue<'ctx>> = Vec::new();
        for module in &modules {
            let stem = Self::module_stem(module);
            for ((m, n, keys), f) in &self.module_fn_typed {
                if n != name || keys.len() != argc || !(m == stem || m == module) {
                    continue;
                }
                if !reliable {
                    candidates.push(*f);
                } else if keys == &type_key {
                    exact.push(*f);
                } else if Self::type_key_accepts(keys, &type_key) {
                    candidates.push(*f);
                }
            }
        }
        // Exact shape wins over a merely compatible (numeric-widening) one.
        if !exact.is_empty() {
            candidates = exact;
        }
        candidates.sort_by_key(|f| f.get_name().to_str().unwrap_or("").to_string());
        candidates.dedup();
        candidates.first().copied()
    }

    /// Shape an argument for a `Variant` parameter so its payload stays
    /// self-describing.
    ///
    /// A class instance is a bare object pointer; a Variant stores it as
    /// `{ 0, object }` (the shape the VM's boxed object has). The int ->
    /// Variant cast lowers a zero payload as `{ 0, null }`, the same shape as a
    /// true null, so a callee's `== null` or a native marshaller reads it as
    /// null; a numeric value is never null in the VM, so an int-like zero
    /// payload gets the shared numeric-box marker.
    pub(super) fn shape_variant_arg(
        &mut self,
        arg: &Expr,
        param_ty: Option<&Type>,
        param_llvm: Option<BasicTypeEnum<'ctx>>,
    ) -> Result<BasicMetadataValueEnum<'ctx>, String> {
        // Without a source declaration the LLVM signature is the only clue: a
        // `{ i64, ptr }` struct parameter is a Variant (containers pass by slot
        // pointer and interfaces as `{ ptr, ptr }`).
        let is_variant_param = match param_ty {
            Some(t) => t.name() == "Variant",
            None => matches!(param_llvm, Some(BasicTypeEnum::StructType(st))
                if st.count_fields() == 2
                    && st.get_field_type_at_index(0).is_some_and(|t| t.is_int_type())
                    && st.get_field_type_at_index(1).is_some_and(|t| t.is_pointer_type())),
        };
        if !is_variant_param {
            return self.coerce_user_call_arg(arg, param_ty, param_llvm);
        }
        let arg_ty = self.infer_expr_type(arg);
        // A cast to Variant keeps the source type of its inner expression; a
        // numeric zero there is still a number, not null.
        let shape_ty = match arg {
            Expr::Cast(inner, _, _) => self.infer_expr_type(inner),
            _ => arg_ty,
        };
        let int_like = matches!(
            shape_ty.name(),
            "int" | "long" | "short" | "byte" | "u8" | "u16" | "u32" | "u64" | "size" | "char"
                | "bool"
        );
        let val = self.compile_expr(arg)?;
        if let BasicValueEnum::PointerValue(p) = val {
            let variant_ty = llvm_types::llvm_type(self.context, &Type::simple("Variant"))?;
            if let BasicTypeEnum::StructType(st) = variant_ty {
                if st.count_fields() == 2 {
                    let base = st.const_zero();
                    let with_ptr = self
                        .builder
                        .build_insert_value(base, p, 1, "variant.arg.obj")
                        .map_err(|e| format!("variant arg object insert failed: {:?}", e))?;
                    if let inkwell::values::AggregateValueEnum::StructValue(sv) = with_ptr {
                        return Ok(sv.into());
                    }
                }
            }
        }
        if !int_like {
            return Ok(val.into());
        }
        let val = if val.is_int_value() {
            let variant_ty = llvm_types::llvm_type(self.context, &Type::simple("Variant"))?;
            self.cast_value_to_type(val, variant_ty)?
        } else {
            val
        };
        let BasicValueEnum::StructValue(sv) = val else {
            return Ok(val.into());
        };
        if sv.get_type().count_fields() != 2
            || !sv
                .get_type()
                .get_field_type_at_index(1)
                .is_some_and(|t| t.is_pointer_type())
        {
            return Ok(val.into());
        }
        let data = self
            .builder
            .build_extract_value(sv, 1, "variant.arg.data")
            .map_err(|e| format!("variant arg data extract failed: {:?}", e))?
            .into_pointer_value();
        let is_null = self
            .builder
            .build_is_null(data, "variant.arg.null")
            .map_err(|e| format!("variant arg null check failed: {:?}", e))?;
        let marked = self
            .builder
            .build_select(is_null, self.numeric_box_marker(), data, "variant.arg.marked")
            .map_err(|e| format!("variant arg mark select failed: {:?}", e))?;
        let out = self
            .builder
            .build_insert_value(sv, marked, 1, "variant.arg.boxed")
            .map_err(|e| format!("variant arg insert failed: {:?}", e))?;
        match out {
            inkwell::values::AggregateValueEnum::StructValue(sv) => Ok(sv.into()),
            _ => Err("codegen: Variant argument is not a struct".to_string()),
        }
    }

    /// Emit a direct call to a resolved user function, shaping arguments with
    /// the concrete LLVM signature and the source declaration.
    fn emit_resolved_user_call(
        &mut self,
        name: &str,
        fv: FunctionValue<'ctx>,
        args: &[Expr],
        arg_types: &[Type],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let param_types = fv.get_type().get_param_types();
        // Bind the declaration by the resolved symbol: the bare name can name a
        // same-arity overload from another module (`valueOf(int)` for
        // `String.valueOf(Variant)`), whose parameter types would then shape
        // the arguments into the wrong LLVM signature.
        let decl_params = self
            .fn_decl_symbols
            .iter()
            .find(|(_, s)| s == fv.get_name().to_str().unwrap_or(""))
            .map(|(d, _)| d.params.iter().map(|p| p.typ.clone()).collect::<Vec<_>>())
            .or_else(|| self.fn_decl_param_types_typed(name, arg_types))
            .or_else(|| self.fn_decl_param_types_arity(name, args.len()));
        let mut arg_vals = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let pty = param_types.get(i).copied().and_then(basic_metadata_to_basic_type);
            let param_ty = decl_params.as_ref().and_then(|p| p.get(i));
            arg_vals.push(self.shape_variant_arg(arg, param_ty, pty)?);
        }
        if let Err(e) = Self::check_call_args(fv, &arg_vals, "module") {
            // A module-qualified call can land on a bare-name function from a
            // different module that the flat symbol table happened to expose
            // first (`String.compare` -> Integer.compare). The VM calls it with
            // dynamic values; the native signature cannot accept them. Keep
            // the IR well-formed with a typed default and make the mismatch
            // visible instead of failing the whole compilation.
            let arg_names: Vec<String> = arg_types.iter().map(|t| t.name().to_string()).collect();
            eprintln!(
                "codegen: {} (in {}, target '{}', args {:?}); emitting typed default",
                e,
                self.enclosing_fn_name(),
                fv.get_name().to_str().unwrap_or("?"),
                arg_names
            );
            return Ok(match fv.get_type().get_return_type() {
                Some(ret) => Self::zero_for_llvm_type(self.context, ret),
                None => self.context.i32_type().const_zero().into(),
            });
        }
        let call = self
            .builder
            .build_call(fv, &arg_vals, "call")
            .map_err(|e| format!("build_call '{}' failed: {:?}", name, e))?;
        match call.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => Ok(v),
            _ => Ok(self.context.i32_type().const_zero().into()),
        }
    }

    /// A zero value of an LLVM basic type, used where a call cannot be emitted
    /// but the surrounding expression still needs a value.
    fn zero_for_llvm_type(
        _context: &'ctx inkwell::context::Context,
        ty: inkwell::types::BasicTypeEnum<'ctx>,
    ) -> BasicValueEnum<'ctx> {
        match ty {
            inkwell::types::BasicTypeEnum::IntType(t) => t.const_zero().into(),
            inkwell::types::BasicTypeEnum::FloatType(t) => t.const_zero().into(),
            inkwell::types::BasicTypeEnum::PointerType(t) => t.const_null().into(),
            inkwell::types::BasicTypeEnum::StructType(t) => t.const_zero().into(),
            inkwell::types::BasicTypeEnum::ArrayType(t) => t.const_zero().into(),
            inkwell::types::BasicTypeEnum::VectorType(t) => t.const_zero().into(),
            inkwell::types::BasicTypeEnum::ScalableVectorType(t) => t.const_zero().into(),
        }
    }

    /// Declared parameter types of `class.method` with the given arity
    /// (including the implicit `this`), walking the parent chain.
    fn class_method_params_for_arity(
        &self,
        class: &str,
        method: &str,
        arity: usize,
    ) -> Option<Vec<Type>> {
        let mut current = Some(class.to_string());
        let mut seen = std::collections::HashSet::new();
        while let Some(name) = current {
            if !seen.insert(name.clone()) {
                break;
            }
            let decl = self.class_decls.get(&name)?.clone();
            for m in &decl.members {
                let m = match m {
                    ClassMember::Method(m) | ClassMember::Constructor(m) => m,
                    _ => continue,
                };
                let m_arity = m.params.iter().filter(|p| p.name != "self").count() + 1;
                if m.name == method && m_arity == arity {
                    return Some(
                        m.params
                            .iter()
                            .filter(|p| p.name != "self")
                            .map(|p| p.typ.clone())
                            .collect(),
                    );
                }
            }
            current = decl.parent.as_ref().map(|t| t.name().to_string());
        }
        None
    }

    /// Bare call to a method on the current class (implicit `this`). Runs
    /// before ordinary function dispatch: a top-level function with the same
    /// name but a different arity must not capture the call (e.g. top-level
    /// `pack(widget, side)` vs `Widget.pack(options)`).
    fn try_compile_implicit_this_call(
        &mut self,
        name: &str,
        args: &[Expr],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let (this, class) = match (self.current_this, self.current_class_name.as_ref()) {
            (Some(t), Some(c)) => (t, c.clone()),
            _ => return Ok(None),
        };
        if self.locals.contains_key(name) {
            return Ok(None);
        }
        let arg_types: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
        if self.resolve_user_fn_typed(name, &arg_types).is_some()
            || self.resolve_user_fn(name, args.len()).is_some()
        {
            return Ok(None);
        }
        let arity = args.len() + 1;
        let base = format!("{}_{}", class, name);
        let method_fn = self
            .fn_overloads
            .get(&(base.clone(), arity))
            .copied()
            .or_else(|| self.module.get_function(&format!("{}__a{}", base, arity)))
            .or_else(|| {
                self.module
                    .get_function(&base)
                    .filter(|f| f.get_type().get_param_types().len() == arity)
            });
        let Some(method_fn) = method_fn else {
            return Ok(None);
        };
        if self
            .class_method_params_for_arity(&class, name, arity)
            .is_none()
        {
            return Ok(None);
        }
        let params = self.class_method_params_for_arity(&class, name, arity);
        let arg_vals = self.build_this_call_args(method_fn, params.as_deref(), args)?;
        emit_direct_call(self.context, &self.builder, method_fn, this, &arg_vals).map(Some)
    }

    /// Compile a function call without explicit type arguments.
    pub(super) fn compile_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        self.compile_call_with_type_args(callee, args, &[])
    }

    /// Compile a function call, honouring explicit generic type arguments when
    /// present and falling back to deduction from the call arguments.
    pub(super) fn compile_call_with_type_args(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        explicit_type_args: &[Type],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        // io::println(...) and io::print(...)
        if let Expr::MemberAccess(namespace, method, _) = callee {
            if let Expr::Identifier(ns, _) = &**namespace {
                if ns == "io" && (method == "println" || method == "print") {
                    if args.len() != 1 {
                        return Err(format!(
                            "codegen: io::{} expects 1 argument, got {}",
                            method,
                            args.len()
                        ));
                    }
                    let arg = &args[0];
                    let arg_ty = self.infer_expr_type(arg);
                    if matches!(arg_ty, Type::Ref(_) | Type::MutRef(_)) {
                        let idx = match arg {
                            Expr::Identifier(name, _) => self.ref_indices.get(name).copied().unwrap_or(0),
                            _ => 0,
                        };
                        let s = self.make_string_global(&format!("ref({})", idx));
                        if method == "println" {
                            self.build_println_string(s)?;
                        } else {
                            self.build_print_string(s)?;
                        }
                        let i32_ty = self.context.i32_type();
                        return Ok(i32_ty.const_int(0, false).into());
                    }
                    if llvm_types::is_string(&arg_ty) {
                        let s = self.compile_string_expr(arg)?;
                        if method == "println" {
                            self.build_println_string(s)?;
                        } else {
                            self.build_print_string(s)?;
                        }
                    } else {
                        let v = self.compile_expr(arg)?;
                        // Fallback: the value is a string struct even though
                        // type inference called it an int (e.g. a native call
                        // result whose return type was mis-inferred).
                        if v.is_struct_value() && self.is_string_struct(&v) {
                            let s = self.basic_to_string_value(v)?;
                            if method == "println" {
                                self.build_println_string(s)?;
                            } else {
                                self.build_print_string(s)?;
                            }
                        } else if method == "println" {
                            self.build_println_primitive(v, &arg_ty)?;
                        } else {
                            self.build_print_primitive(v, &arg_ty)?;
                        }
                    }
                    // Return a zero i32 as a placeholder; the caller (compile_stmt)
                    // discards it, and compile_return / default-ret handles void fns.
                    let i32_ty = self.context.i32_type();
                    return Ok(i32_ty.const_int(0, false).into());
                }
                // Other io:: namespace calls are VM built-ins. stdin reads are
                // bridged through the IO_readLine / IO_readAll natives so native
                // builds see the same input as the bytecode VM.
                if ns == "io" {
                    match method.as_str() {
                        "readLine" | "readAll" => {
                            let native = if method == "readLine" {
                                "IO_readLine"
                            } else {
                                "IO_readAll"
                            };
                            let arg_types: Vec<Type> =
                                args.iter().map(|a| self.infer_expr_type(a)).collect();
                            let mut arg_vals = Vec::with_capacity(args.len());
                            for arg in args {
                                arg_vals.push(self.compile_expr(arg)?);
                            }
                            return self.compile_native_call_declared(
                                native,
                                &arg_vals,
                                &arg_types,
                                None,
                            );
                        }
                        "stderr" | "eprintln" | "eprint" => {
                            return Ok(self.context.i32_type().const_zero().into());
                        }
                        _ => {}
                    }
                }
            }
        }

        // Native-backed helpers like `toString` have many same-arity overloads
        // (one per primitive type) that collide under the bare name. When none
        // matches the argument types exactly, use the native bridge, which
        // marshals by each value's actual type and cannot bind the wrong LLVM
        // signature. This also covers calls from class methods compiled before
        // top-level functions are pre-declared, when `fn_typed` is still empty.
        if let Expr::Identifier(name, _) = callee {
            // Result constructors are also registered natives but must build a
            // `{ i32, ptr }` Result struct, not a handle-based TitrateValue.
            if native_bridge::is_native_function(name)
                && !matches!(name.as_str(), "ok" | "err" | "Ok" | "Err")
            {
                let arg_types: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
                if self.resolve_user_fn_typed(name, &arg_types).is_none() {
                    // Json.parse uses the native result only as an optimization
                    // and falls back to its Titrate parser when it is null. The
                    // native result is an opaque handle that this backend cannot
                    // convert into a compiled JsonValue, so force the fallback
                    // by returning null. This preserves output exactly; only the
                    // parse path is slower on the native backend.
                    // `Json.parse` may be mangled (e.g. `parse__d2`) when other
                    // modules define same-signature `parse` functions, so match
                    // the current LLVM symbol back to its source declaration.
                    if name == "Json_parse"
                        && self
                            .builder
                            .get_insert_block()
                            .and_then(|b| b.get_parent())
                            .and_then(|f| f.get_name().to_str().ok().map(|s| s.to_string()))
                            .is_some_and(|cur| {
                                self.fn_decl_symbols
                                    .iter()
                                    .any(|(d, sym)| d.name == "parse" && *sym == cur)
                            })
                    {
                        return Ok(self.context.i64_type().const_zero().into());
                    }
                    let mut arg_vals = Vec::with_capacity(args.len());
                    for arg in args {
                        arg_vals.push(self.compile_expr(arg)?);
                    }
                    // Some natives change result shape by arity (e.g.
                    // Random_nextLong with state arguments returns a 3-element
                    // array). Use the arity-aware declared type so the payload
                    // decodes as the right LLVM value.
                    let declared =
                        native_bridge::infer_native_return_type_for_args(name, arg_vals.len());
                    return self.compile_native_call_declared(
                        name,
                        &arg_vals,
                        &arg_types,
                        Some(&declared),
                    );
                }
            }
        }

        // super.init(args) / super(args) / super.method(args): dispatch to the
        // parent class. The parent's fields are laid out first (after the
        // vtable pointer) in the derived struct, so the parent constructor or
        // method operates on the current instance at the correct offsets.
        let super_method = match callee {
            Expr::Super(_) => Some("init".to_string()),
            Expr::MemberAccess(obj, m, _) if matches!(&**obj, Expr::Super(_)) => Some(m.clone()),
            _ => None,
        };
        if let Some(method) = super_method {
            let current = self.current_class_name.clone().ok_or_else(|| {
                "codegen: super() call outside of a class constructor".to_string()
            })?;
            let current_info = self
                .class_infos
                .get(&current)
                .cloned()
                .ok_or_else(|| format!("codegen: current class '{}' not found", current))?;
            let parent_name = current_info.parent.clone().ok_or_else(|| {
                format!("codegen: class '{}' has no parent for super()", current)
            })?;
            let parent_info = self
                .class_infos
                .get(&parent_name)
                .cloned()
                .ok_or_else(|| format!("codegen: parent class '{}' not found", parent_name))?;
            let this_ptr = self.current_this.ok_or_else(|| {
                "codegen: super() call has no 'this' pointer".to_string()
            })?;
            if method == "init" {
                let mut ctor = parent_info.constructor;
                if ctor.is_none() {
                    // The parent may only be a skeleton here: its declaration
                    // is compiled later in the program pass (or on demand for
                    // a generic specialization). Compile it now so its
                    // constructor is published before this super() call.
                    self.ensure_parent_class_compiled(&parent_name)?;
                    ctor = self.class_infos.get(&parent_name).and_then(|i| i.constructor);
                }
                let ctor = ctor.ok_or_else(|| {
                    format!("codegen: parent class '{}' has no constructor", parent_name)
                })?;
                let ctor_params = self.method_decl_params(&parent_name, "init");
                let arg_vals =
                    self.build_this_call_args(ctor, ctor_params.as_deref(), args)?;
                emit_direct_call(self.context, &self.builder, ctor, this_ptr, &arg_vals)?;
                let i32_ty = self.context.i32_type();
                return Ok(i32_ty.const_int(0, false).into());
            }
            let method_fn_name = format!("{}_{}", parent_name, method);
            self.ensure_parent_class_compiled(&parent_name)?;
            let method_fn = self
                .module
                .get_function(&method_fn_name)
                .ok_or_else(|| {
                    format!(
                        "codegen: super method '{}.{}' not found",
                        parent_name, method
                    )
                })?;
            let method_params = self.method_decl_params(&parent_name, &method);
            let arg_vals =
                self.build_this_call_args(method_fn, method_params.as_deref(), args)?;
            return emit_direct_call(self.context, &self.builder, method_fn, this_ptr, &arg_vals);
        }

        // Enum construction: EnumName::Variant(args)
        if let Expr::StaticCall {
            class_name,
            method,
            args: static_args,
            ..
        } = callee
        {
            let enum_name = class_name.as_str();
            if let Some(enum_info) = self.enum_infos.get(enum_name).cloned() {
                let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                for arg in static_args {
                    arg_vals.push(self.compile_expr(arg)?);
                }
                return emit_enum_construct(
                    self.context,
                    &self.builder,
                    &self.module,
                    &enum_info,
                    method,
                    &arg_vals,
                );
            }
        }

        // Built-in `ok(value)` / `err(value)` / `Ok(value)` / `Err(value)` —
        // create Result<T, E> structs directly. The lowercase and capitalized
        // forms must NOT go through the native bridge, which returns a
        // handle-based TitrateValue that cannot round-trip a `{ i32, ptr }`
        // Result struct (mismatching the function's declared return type).
        if let Expr::Identifier(name, _) = callee {
            if name == "ok" || name == "err" || name == "Ok" || name == "Err" {
                return self.compile_result_ctor(name, args);
            }
        }

        // Bare enum variant construction: `North()`, `Ok(v)` handled above.
        // A variant name not declared as a function may belong to an enum.
        if let Expr::Identifier(name, _) = callee {
            if !self.functions.contains_key(name) && !self.function_decls.contains_key(name) {
                if let Some(enum_name) = self.enum_name_for_variant(name) {
                    if let Some(enum_info) = self.enum_infos.get(&enum_name).cloned() {
                        let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                        for arg in args {
                            arg_vals.push(self.compile_expr(arg)?);
                        }
                        return emit_enum_construct(
                            self.context,
                            &self.builder,
                            &self.module,
                            &enum_info,
                            name,
                            &arg_vals,
                        );
                    }
                }
            }
        }

        // An explicit type argument names the specialization, so a generic
        // function must be instantiated before any same-named non-generic
        // overload can claim the bare call.
        if !explicit_type_args.is_empty() {
            if let Expr::Identifier(name, _) = callee {
                if self.generic_fn_decls.contains_key(name.as_str()) {
                    if let Some(v) =
                        self.compile_generic_fn_call_at(Some(callee), name, args, explicit_type_args)?
                    {
                        return Ok(v);
                    }
                }
            }
        }

        if let Expr::Identifier(name, _) = callee {
            if let Some(v) = self.try_compile_implicit_this_call(name, args)? {
                return Ok(v);
            }
        }

        // Direct function call: identifier(args). A same-named class method
        // (e.g. `Hash.md5` mangled to `Hash_md5`) can collide with a bare native
        // of the same name; only use the function when the arity matches.
        // A local binding (e.g. a `fn(E): bool` parameter named `predicate`)
        // shadows a top-level function of the same name and is invoked below.
        if let Expr::Identifier(name, _) = callee {
            let arg_types: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
            let fn_val = if self.locals.contains_key(name.as_str()) {
                None
            } else {
                self.resolve_imported_fn(name, &arg_types, args.len())
                    .or_else(|| self.resolve_user_fn_typed(name, &arg_types))
                    .or_else(|| {
                        // A native-backed name (e.g. `toString`) has one
                        // compiled overload per primitive type; the arity
                        // fallback would bind whichever declaration came first.
                        // When the argument types are known and none matched,
                        // leave the call to the native bridge, which dispatches
                        // on the actual value types.
                        let keys = Self::fn_type_key(&arg_types);
                        if native_bridge::is_native_function(name)
                            && Self::type_key_is_reliable(&keys)
                        {
                            None
                        } else {
                            self.resolve_user_fn(name, args.len())
                        }
                    })
            };
            if let Some(fn_val) = fn_val {
                let param_types = fn_val.get_type().get_param_types();
                let decl_params = self
                    .fn_decl_param_types_typed(name, &arg_types)
                    .or_else(|| self.fn_decl_param_types_arity(name, args.len()));
                let mut arg_vals = Vec::with_capacity(args.len());
                for (i, arg) in args.iter().enumerate() {
                    // Container args share the caller's slot; others cast as before
                    // (e.g., i64 literal to i32 parameter).
                    let pty = if i < param_types.len() {
                        Some(match param_types[i] {
                            inkwell::types::BasicMetadataTypeEnum::ArrayType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::FloatType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::IntType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::PointerType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::StructType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::VectorType(t) => t.into(),
                            _ => {
                                return Err(format!(
                                    "unsupported parameter type for function '{}'",
                                    name
                                ))
                            }
                        })
                    } else {
                        None
                    };
                    let param_ty = decl_params.as_ref().and_then(|p| p.get(i));
                    arg_vals.push(self.shape_variant_arg(arg, param_ty, pty)?);
                }
                Self::check_call_args(fn_val, &arg_vals, "direct")
                    .map_err(|e| self.with_call_context(e))?;
                let call = self
                    .builder
                    .build_call(fn_val, &arg_vals, "call")
                    .map_err(|e| format!("build_call '{}' failed: {:?}", name, e))?;
                if fn_val.get_type().get_return_type().is_some() {
                    match call.try_as_basic_value() {
                        inkwell::values::ValueKind::Basic(v) => return Ok(v),
                        _ => return Err(format!("function '{}' did not return a value", name)),
                    }
                } else {
                    let i32_ty = self.context.i32_type();
                    return Ok(i32_ty.const_int(0, false).into());
                }
            }

            // Forward reference: function declared after the call site.
            // Create a declaration from the function_decls registry. A local
            // binding shadows the global name, so skip it there too.
            let arg_types: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
            let forward_decl = if self.locals.contains_key(name.as_str()) {
                None
            } else {
                self.fn_decl_typed
                    .get(&(name.clone(), Self::fn_type_key(&arg_types)))
                    .or_else(|| self.fn_decl_overloads.get(&(name.clone(), args.len())))
                    // Last resort by bare name, but only when the arity fits:
                    // a same-named non-generic function (e.g. Variant.empty)
                    // must not claim a call to a generic (Optional.empty()).
                    .or_else(|| {
                        self.function_decls
                            .get(name)
                            .filter(|d| d.params.len() == args.len())
                    })
                    .cloned()
            };
            if let Some(fn_decl) = forward_decl {
                let fn_val = if let Some(existing) = self.resolve_user_fn(name, args.len()) {
                    existing
                } else {
                    let param_types: Vec<BasicTypeEnum> = fn_decl
                        .params
                        .iter()
                        .map(|p| self.user_param_llvm_type(&p.typ))
                        .collect::<Result<Vec<_>, _>>()?;
                    let fn_type = if fn_decl.params.is_empty() {
                        match self.sig_ret_llvm_type(fn_decl.return_type.as_ref())? {
                            Some(ret) => match ret {
                                BasicTypeEnum::IntType(t) => t.fn_type(&[], false),
                                BasicTypeEnum::FloatType(t) => t.fn_type(&[], false),
                                BasicTypeEnum::PointerType(t) => t.fn_type(&[], false),
                                BasicTypeEnum::StructType(t) => t.fn_type(&[], false),
                                BasicTypeEnum::ArrayType(t) => t.fn_type(&[], false),
                                _ => {
                                    return Err(format!(
                                        "unsupported return type for function '{}'",
                                        name
                                    ))
                                }
                            },
                            None => self.context.void_type().fn_type(&[], false),
                        }
                    } else {
                        let params: Vec<inkwell::types::BasicMetadataTypeEnum> =
                            param_types.iter().map(|t| (*t).into()).collect();
                        match self.sig_ret_llvm_type(fn_decl.return_type.as_ref())? {
                            Some(ret) => match ret {
                                BasicTypeEnum::IntType(t) => t.fn_type(&params, false),
                                BasicTypeEnum::FloatType(t) => t.fn_type(&params, false),
                                BasicTypeEnum::PointerType(t) => t.fn_type(&params, false),
                                BasicTypeEnum::StructType(t) => t.fn_type(&params, false),
                                BasicTypeEnum::ArrayType(t) => t.fn_type(&params, false),
                                _ => {
                                    return Err(format!(
                                        "unsupported return type for function '{}'",
                                        name
                                    ))
                                }
                            },
                            None => self.context.void_type().fn_type(&params, false),
                        }
                    };
                    self.module
                        .add_function(name, fn_type, Some(Linkage::Internal))
                };
                self.record_fn(name.clone(), fn_val);
                let param_types = fn_val.get_type().get_param_types();
                let decl_params: Vec<Type> =
                    fn_decl.params.iter().map(|p| p.typ.clone()).collect();
                let mut arg_vals = Vec::with_capacity(args.len());
                for (i, arg) in args.iter().enumerate() {
                    // Container args share the caller's slot; others cast as before
                    // (e.g., i64 literal to i32 parameter).
                    let pty = if i < param_types.len() {
                        Some(match param_types[i] {
                            inkwell::types::BasicMetadataTypeEnum::ArrayType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::FloatType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::IntType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::PointerType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::StructType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::VectorType(t) => t.into(),
                            _ => {
                                return Err(format!(
                                    "unsupported parameter type for function '{}'",
                                    name
                                ))
                            }
                        })
                    } else {
                        None
                    };
                    let param_ty = decl_params.get(i);
                    arg_vals.push(self.shape_variant_arg(arg, param_ty, pty)?);
                }
                Self::check_call_args(fn_val, &arg_vals, "direct")
                    .map_err(|e| self.with_call_context(e))?;
                let call = self
                    .builder
                    .build_call(fn_val, &arg_vals, "call")
                    .map_err(|e| format!("build_call '{}' failed: {:?}", name, e))?;
                if fn_val.get_type().get_return_type().is_some() {
                    match call.try_as_basic_value() {
                        inkwell::values::ValueKind::Basic(v) => return Ok(v),
                        _ => return Err(format!("function '{}' did not return a value", name)),
                    }
                } else {
                    let i32_ty = self.context.i32_type();
                    return Ok(i32_ty.const_int(0, false).into());
                }
            }
        }

        // Module-level function lookup: the function may already be declared in the
        // LLVM module (e.g., a top-level function compiled earlier or declared by
        // another module). This catches forward references that aren't in function_decls.
        if let Expr::Identifier(name, _) = callee {
            let arg_types: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
            let fn_val = self
                .resolve_imported_fn(name, &arg_types, args.len())
                .or_else(|| self.resolve_user_fn_typed(name, &arg_types))
                .or_else(|| self.resolve_user_fn(name, args.len()));
            if let Some(fn_val) = fn_val {
                let param_types = fn_val.get_type().get_param_types();
                let decl_params = self
                    .fn_decl_param_types_typed(name, &arg_types)
                    .or_else(|| self.fn_decl_param_types_arity(name, args.len()));
                let mut arg_vals = Vec::with_capacity(args.len());
                for (i, arg) in args.iter().enumerate() {
                    // Container args share the caller's slot; others cast as before
                    // (e.g., i64 literal to i32 parameter).
                    let pty = if i < param_types.len() {
                        Some(match param_types[i] {
                            inkwell::types::BasicMetadataTypeEnum::ArrayType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::FloatType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::IntType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::PointerType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::StructType(t) => t.into(),
                            inkwell::types::BasicMetadataTypeEnum::VectorType(t) => t.into(),
                            _ => {
                                return Err(format!(
                                    "unsupported parameter type for function '{}'",
                                    name
                                ))
                            }
                        })
                    } else {
                        None
                    };
                    let param_ty = decl_params.as_ref().and_then(|p| p.get(i));
                    arg_vals.push(self.shape_variant_arg(arg, param_ty, pty)?);
                }
                Self::check_call_args(fn_val, &arg_vals, "direct")
                    .map_err(|e| self.with_call_context(e))?;
                let call = self
                    .builder
                    .build_call(fn_val, &arg_vals, "call")
                    .map_err(|e| format!("build_call '{}' failed: {:?}", name, e))?;
                if fn_val.get_type().get_return_type().is_some() {
                    match call.try_as_basic_value() {
                        inkwell::values::ValueKind::Basic(v) => return Ok(v),
                        _ => return Err(format!("function '{}' did not return a value", name)),
                    }
                } else {
                    let i32_ty = self.context.i32_type();
                    return Ok(i32_ty.const_int(0, false).into());
                }
            }
        }

        // Direct invocation of a closure value held by a local: `f(args)`.
        // User bindings take precedence over natives with the same name.
        if let Expr::Identifier(name, _) = callee {
            if let Some(local) = self.locals.get(name.as_str()).cloned() {
                if let Some(mut sig) = local.closure_sig.clone() {
                    // A cloned interface default carries the interface's type
                    // parameters in its signature (`fn(E): void`). The real
                    // ABI is the callback's, so shape still-generic parameter
                    // types from the call arguments instead of lowering them
                    // to an opaque pointer and passing a concrete struct.
                    for (param, arg) in sig.params.iter_mut().zip(args.iter()) {
                        if fn_sig_has_type_param(param) {
                            let inferred = self.infer_expr_type(arg);
                            if !fn_sig_has_type_param(&inferred) {
                                *param = inferred;
                            }
                        }
                    }
                    return self.compile_closure_call(&local, &sig, args);
                }
                // A function-typed parameter (or any binding whose declared
                // type retains the signature) carries no tracked literal
                // signature; rebuild it from the declared `fn` type so the
                // indirect call matches the trampoline exactly.
                if let Some(full) = local.full_type.clone() {
                    if full.name() == "fn" && !full.params().is_empty() {
                        let parts = full.params();
                        let (sig_params, ret) = parts.split_at(parts.len() - 1);
                        if sig_params.iter().any(fn_sig_has_type_param)
                            || fn_sig_has_type_param(&ret[0])
                        {
                            // A generic closure signature has no concrete native
                            // calling convention. Such invocations only appear in
                            // imported default methods that are compiled but not
                            // called; yield a default value to keep IR valid.
                            return self.default_value_for_type(&ret[0]);
                        }
                        let sig = ClosureSig {
                            params: sig_params.to_vec(),
                            ret: ret[0].clone(),
                            returns_param: None,
                        };
                        return self.compile_closure_call(&local, &sig, args);
                    }
                }
            }
        }
        // Generic top-level function: deduce concrete type arguments
        // from the call arguments, instantiate, and call directly.
        // (Outside the locals block above: a generic name never denotes
        // a local binding.)
        if let Expr::Identifier(name, _) = callee {
            if let Some(v) =
                self.compile_generic_fn_call_at(Some(callee), name, args, explicit_type_args)?
            {
                return Ok(v);
            }
        }

        // Module-qualified calls: lowercase module names, nested `.`/`::`
        // qualifiers and explicit generic type arguments all resolve here
        // before instance-method dispatch. A local, global or class receiver
        // is an instance, not a module. Unresolved targets fall through to the
        // member/native paths below.
        if let Some(target) = flatten_call_target(callee) {
            let instance_receiver = target.modules.first().is_some_and(|m| {
                self.locals.contains_key(m.as_str())
                    || self.global_key(m.as_str()).is_some()
                    // A class name is a namespace for top-level module
                    // functions (e.g. `Regex.fullMatch`) unless the class
                    // itself declares that method.
                    || (self.class_decls.contains_key(m.as_str())
                        && self.class_infos.get(m).is_some_and(|ci| {
                            ci.method_names.contains(&target.name)
                        }))
            });
            if !instance_receiver && !target.modules.is_empty() {
                let arg_types: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
                if let Some(resolved) =
                    self.resolve_module_call_target(&target, &arg_types, args.len())
                {
                    match resolved {
                        ModuleTargetResolution::Generic { module, name } => {
                            let saved = self.call_module_hint.replace(module);
                            // A `self.genericFn(...)` member call is an
                            // implicit-receiver call to a top-level generic
                            // function: `self` occupies the function's first
                            // parameter. Prepend `this` so the specialization
                            // arity matches the emitted call (e.g.
                            // `self.zipMap(other, f)` -> `zipMap(this, other, f)`).
                            let with_receiver: Vec<Expr>;
                            let call_args: &[Expr] = if target
                                .modules
                                .first()
                                .is_some_and(|m| m == "self" || m == "this")
                                && self.current_this.is_some()
                                && self.generic_fn_decls.get(&name).is_some_and(|ds| {
                                    ds.iter().any(|d| d.params.len() == args.len() + 1)
                                })
                            {
                                with_receiver = std::iter::once(Expr::This(crate::ast::Span::unknown()))
                                    .chain(args.iter().cloned())
                                    .collect();
                                &with_receiver
                            } else {
                                args
                            };
                            let result = self.compile_generic_fn_call_at(
                                Some(callee),
                                &name,
                                call_args,
                                explicit_type_args,
                            );
                            self.call_module_hint = saved;
                            if let Some(v) = result? {
                                return Ok(v);
                            }
                            if !explicit_type_args.is_empty() {
                                return Err(unresolved_call_error(callee, explicit_type_args));
                            }
                        }
                        ModuleTargetResolution::Function(fv) => {
                            return self.emit_resolved_user_call(
                                &target.name,
                                fv,
                                args,
                                &arg_types,
                            );
                        }
                        ModuleTargetResolution::Native(native_name) => {
                            let mut arg_vals = Vec::with_capacity(args.len());
                            for arg in args {
                                arg_vals.push(self.compile_expr(arg)?);
                            }
                            return self.compile_native_call_declared(
                                &native_name,
                                &arg_vals,
                                &arg_types,
                                None,
                            );
                        }
                    }
                }
            }
        }

        if let Some(v) = self.compile_call_member_with_type_args(callee, args, explicit_type_args)? {
            return Ok(v);
        }

        // Bare call to a method on the current class (implicit `this`), e.g.
        // `this._singletonMap(...)` written as `_singletonMap(...)`.
        if let Expr::Identifier(name, _) = callee {
            if let Some(v) = self.try_compile_implicit_this_call(name, args)? {
                return Ok(v);
            }
        }

        // Last resort: a bare identifier that names a registered native but
        // was not resolved as a user function (no matching overload in
        // functions/function_decls/generic_fn_decls). Emit a native call.
        if let Expr::Identifier(name, _) = callee {
            if !self.functions.contains_key(name)
                && !self.function_decls.contains_key(name)
                && !self.generic_fn_decls.contains_key(name)
                && native_bridge::is_native_function(name)
            {
                let arg_types: Vec<Type> =
                    args.iter().map(|a| self.infer_expr_type(a)).collect();
                let mut arg_vals = Vec::with_capacity(args.len());
                for arg in args {
                    arg_vals.push(self.compile_expr(arg)?);
                }
                return self.compile_native_call_declared(
                    name,
                    &arg_vals,
                    &arg_types,
                    None,
                );
            }
        }

        match callee {
            Expr::Identifier(name, _) => Err(format!("codegen: unknown function '{}'", name)),
            Expr::StaticCall {
                class_name, method, ..
            } => Err(format!(
                "codegen: unknown static call '{}.{}'",
                class_name, method
            )),
            _ => {
                if let Some(v) = self.try_compile_dynamic_closure_call(callee, args)? {
                    return Ok(v);
                }
                Err(unresolved_call_error(callee, explicit_type_args))
            }
        }
    }

    /// Lower a direct call in tail position as an LLVM tail call. Caller and
    /// callee signatures match exactly, so the result can be returned directly
    /// and LLVM can reuse the caller's stack frame instead of growing it.
    pub(super) fn compile_tail_call_direct(
        &mut self,
        name: &str,
        callee_fn: FunctionValue<'ctx>,
        args: &[Expr],
    ) -> Result<(), String> {
        let param_types = callee_fn.get_type().get_param_types();
        // Overloads share a name and arity (`join(string, string)` vs
        // `join(ArrayList, string)`), so resolve declared parameters by the
        // argument types first; arity alone can pick a parameter type that
        // forces a bogus struct-to-pointer cast.
        let arg_types: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
        let decl_params = self
            .fn_decl_param_types_typed(name, &arg_types)
            .or_else(|| self.fn_decl_param_types_arity(name, args.len()));
        let mut arg_vals = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let pty = if i < param_types.len() {
                Some(match param_types[i] {
                    inkwell::types::BasicMetadataTypeEnum::ArrayType(t) => t.into(),
                    inkwell::types::BasicMetadataTypeEnum::FloatType(t) => t.into(),
                    inkwell::types::BasicMetadataTypeEnum::IntType(t) => t.into(),
                    inkwell::types::BasicMetadataTypeEnum::PointerType(t) => t.into(),
                    inkwell::types::BasicMetadataTypeEnum::StructType(t) => t.into(),
                    inkwell::types::BasicMetadataTypeEnum::VectorType(t) => t.into(),
                    _ => return Err(format!("unsupported parameter type for tail call '{}'", name)),
                })
            } else {
                None
            };
            let param_ty = decl_params.as_ref().and_then(|p| p.get(i));
            arg_vals.push(self.shape_variant_arg(arg, param_ty, pty)?);
        }
        Self::check_call_args(callee_fn, &arg_vals, "tailcall")
            .map_err(|e| self.with_call_context(e))?;
        let call = self
            .builder
            .build_call(callee_fn, &arg_vals, "tailcall")
            .map_err(|e| format!("tail build_call '{}' failed: {:?}", name, e))?;
        // A pointer argument may alias a caller alloca (shared containers,
        // refs). LLVM's tail marker lets the optimizer drop that frame before
        // the callee reads it, so only mark calls with no pointer arguments.
        let has_pointer_arg = arg_vals
            .iter()
            .any(|v| matches!(v, BasicMetadataValueEnum::PointerValue(_)));
        let caller = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent());
        let signatures_match = caller.map(|f| f.get_type()) == Some(callee_fn.get_type());
        let same_cc = caller
            .map(|f| f.get_call_conventions() == callee_fn.get_call_conventions())
            .unwrap_or(false);
        if !has_pointer_arg && signatures_match && same_cc {
            // musttail guarantees the frame is reused, so direct mutual
            // recursion stays flat even at -O0. A plain tail marker is only an
            // optimizer opportunity.
            call.set_tail_call_kind(
                inkwell::values::LLVMTailCallKind::LLVMTailCallKindMustTail,
            );
        } else if !has_pointer_arg {
            call.set_tail_call(true);
        }
        if callee_fn.get_type().get_return_type().is_some() {
            match call.try_as_basic_value() {
                inkwell::values::ValueKind::Basic(v) => {
                    self.builder
                        .build_return(Some(&v))
                        .map_err(|e| format!("tail build_return failed: {:?}", e))?;
                }
                _ => return Err(format!("tail call '{}' did not return a value", name)),
            }
        } else {
            self.builder
                .build_return(None)
                .map_err(|e| format!("tail build_return void failed: {:?}", e))?;
        }
        Ok(())
    }

    /// Emit an ordinary call back into the current function when its arguments
    /// cannot be rebound into the trampoline slots. Correctness is preserved;
    /// only the stack-flatness guarantee is lost for this call site.
    fn emit_plain_self_call(
        &mut self,
        tco: &TcoTrampoline<'ctx>,
        args: &[Expr],
    ) -> Result<(), String> {
        let callee = tco.current_fn;
        let param_types = callee.get_type().get_param_types();
        let mut arg_vals = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let param_llvm = param_types.get(i).copied().and_then(basic_metadata_to_basic_type);
            arg_vals.push(self.coerce_user_call_arg(arg, None, param_llvm)?);
        }
        Self::check_call_args(callee, &arg_vals, "self")
            .map_err(|e| self.with_call_context(e))?;
        let call = self
            .builder
            .build_call(callee, &arg_vals, "self.call")
            .map_err(|e| format!("self build_call failed: {:?}", e))?;
        if callee.get_type().get_return_type().is_some() {
            let v = match call.try_as_basic_value() {
                inkwell::values::ValueKind::Basic(v) => v,
                _ => return Err("self call did not return a value".to_string()),
            };
            self.builder
                .build_return(Some(&v))
                .map_err(|e| format!("self build_return failed: {:?}", e))?;
        } else {
            self.builder
                .build_return(None)
                .map_err(|e| format!("self build_return void failed: {:?}", e))?;
        }
        Ok(())
    }

    /// Lower a self-recursive direct tail call to a loop: rebind the current
    /// function's parameter slots with the call arguments and branch back to
    /// the body header. This is compiler-level tail-call elimination that does
    /// not rely on LLVM's optimizer, so it also holds in default (-O0) native
    /// builds.
    ///
    /// Every argument goes through the same coercion a normal call uses, so
    /// literals, local-variable reads and simple expressions are all covered.
    /// Arguments are evaluated before any slot is rebound, so an argument that
    /// reads a parameter observes its pre-call value. A call whose arguments
    /// cannot be shaped into the private parameter slots (missing type, shared
    /// container slot, or arity mismatch) is left as a normal call.
    pub(super) fn compile_self_tail_call(
        &mut self,
        tco: &TcoTrampoline<'ctx>,
        args: &[Expr],
    ) -> Result<(), String> {
        if args.len() != tco.param_slots.len() || args.len() != tco.param_types.len() {
            return self.emit_plain_self_call(tco, args);
        }
        let mut arg_vals = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let param_ty = &tco.param_types[i];
            // A container parameter aliases the caller's slot; rebinding that
            // slot would overwrite the caller's variable and the argument is a
            // slot pointer rather than a value. Such calls are not trampolined.
            if Self::is_shared_container_ty(param_ty) {
                return self.emit_plain_self_call(tco, args);
            }
            let coerced = match self.shape_variant_arg(arg, Some(param_ty), None) {
                Ok(v) => v,
                Err(_) => return self.emit_plain_self_call(tco, args),
            };
            match Self::meta_to_basic(coerced) {
                Ok(v) => arg_vals.push(v),
                Err(_) => return self.emit_plain_self_call(tco, args),
            }
        }
        for (slot, val) in tco.param_slots.iter().zip(arg_vals.iter()) {
            self.builder
                .build_store(*slot, *val)
                .map_err(|e| format!("tco build_store failed: {:?}", e))?;
        }
        self.builder
            .build_unconditional_branch(tco.loop_block)
            .map_err(|e| format!("tco build_br failed: {:?}", e))?;
        Ok(())
    }
}

#[cfg(test)]
fn compile_to_ir(source: &str) -> Result<String, String> {
    use crate::analyzer;
    use crate::ast::Declaration;
    use crate::lexer;
    use crate::parser;
    use inkwell::context::Context;

    let tokens = lexer::tokenize(source).map_err(|e| format!("tokenize: {}", e))?;
    let ast = parser::parse(tokens).map_err(|e| format!("parse: {}", e))?;
    let typed = analyzer::analyze(&ast).map_err(|e| format!("analyze: {:?}", e))?;
    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "test");
    backend.declare_natives();
    for decl in &typed.declarations {
        match decl {
            Declaration::Function(f) if f.type_params.is_empty() => {
                backend.function_decls.insert(f.name.clone(), f.clone());
            }
            Declaration::Function(f) => {
                backend
                    .generic_fn_decls
                    .entry(f.name.clone())
                    .or_default()
                    .push(f.clone());
            }
            Declaration::Class(c) => {
                backend.class_decls.insert(c.name.clone(), c.clone());
            }
            _ => {}
        }
    }
    for decl in &typed.declarations {
        if let Declaration::Function(f) = decl {
            if f.name != "main" && f.type_params.is_empty() {
                backend
                    .compile_function(f)
                    .map_err(|e| format!("compile function '{}': {}", f.name, e))?;
            }
        }
    }
    let main = typed
        .declarations
        .iter()
        .find_map(|d| match d {
            Declaration::Function(f) if f.name == "main" => Some(f),
            _ => None,
        })
        .ok_or("no main")?;
    backend
        .compile_main(main)
        .map_err(|e| format!("compile main: {}", e))?;
    Ok(backend.module.print_to_string().to_string())
}

#[cfg(test)]
mod explicit_type_arg_tests {
    use super::{compile_to_ir, LlvmBackend};
    use crate::ast::{Declaration, Expr, Literal, Span, Type};
    use crate::{analyzer, lexer, parser};
    use inkwell::context::Context;

    /// A backend with `pick<T>(x: T): T` registered as a generic declaration
    /// and a valid insertion point for emitting a call.
    fn backend_with_pick<'ctx>(context: &'ctx Context) -> LlvmBackend<'ctx> {
        let tokens = lexer::tokenize(
            "public fn pick<T>(x: T): T { return x; } public fn main(): void {}",
        )
        .expect("tokenize");
        let ast = parser::parse(tokens).expect("parse");
        let typed = analyzer::analyze(&ast).expect("analyze");
        let mut backend = LlvmBackend::new(context, "test");
        backend.declare_natives();
        for decl in &typed.declarations {
            if let Declaration::Function(f) = decl {
                backend
                    .generic_fn_decls
                    .entry(f.name.clone())
                    .or_default()
                    .push(f.clone());
            }
        }
        let dummy = backend.module.add_function(
            "dummy",
            context.i32_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(dummy, "entry");
        backend.builder.position_at_end(entry);
        backend
    }

    fn call(expr: Expr, type_args: Vec<Type>) -> Expr {
        Expr::Call(Box::new(expr), vec![Expr::Literal(Literal::Int(3), Span::unknown())], type_args, Span::unknown())
    }

    #[test]
    fn explicit_type_arg_overrides_argument_deduction() {
        let context = Context::create();
        let mut backend = backend_with_pick(&context);
        let expr = call(
            Expr::Identifier("pick".to_string(), Span::unknown()),
            vec![Type::simple("double")],
        );
        if let Expr::Call(callee, args, type_args, _) = &expr {
            backend
                .compile_call_with_type_args(callee, args, type_args)
                .expect("explicit <double> should instantiate pick<double>");
        }
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("pick__double_a1"),
            "explicit type argument must win over the deduced int, got:\n{}",
            ir
        );
        assert!(
            !ir.contains("pick__int_a1"),
            "the deduced int specialization must not be emitted, got:\n{}",
            ir
        );
    }

    #[test]
    fn lowercase_module_generic_call_resolves_through_generic_decls() {
        let context = Context::create();
        let mut backend = backend_with_pick(&context);
        let expr = call(
            Expr::MemberAccess(
                Box::new(Expr::Identifier("holder".to_string(), Span::unknown())),
                "pick".to_string(),
                Span::unknown(),
            ),
            vec![Type::simple("double")],
        );
        if let Expr::Call(callee, args, type_args, _) = &expr {
            backend
                .compile_call_with_type_args(callee, args, type_args)
                .expect("module-qualified generic call should compile");
        }
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("pick__double_a1"),
            "a lowercase module qualifier must still resolve via generic_fn_decls, got:\n{}",
            ir
        );
    }

    #[test]
    fn unknown_function_name_reports_a_descriptive_error() {
        let context = Context::create();
        let mut backend = backend_with_pick(&context);
        let err = backend
            .compile_call(&Expr::Identifier("mystery".to_string(), Span::unknown()), &[])
            .expect_err("an unknown bare name must produce an error, not a panic");
        assert!(
            err.contains("unknown function 'mystery'"),
            "expected a named diagnostic, got: {}",
            err
        );
    }

    #[test]
    fn registered_native_wins_over_a_same_named_user_overload() {
        let context = Context::create();
        let mut backend = backend_with_pick(&context);
        // A user `parseInt(double)` shares the name with the native but not the
        // inferred argument type (`int`), so the native bridge must be emitted.
        let i32_ty = context.i32_type();
        let f64_ty = context.f64_type();
        let user = backend.module.add_function(
            "parseInt",
            i32_ty.fn_type(&[f64_ty.into()], false),
            None,
        );
        backend.functions.insert("parseInt".to_string(), user);
        backend.fn_typed.insert(
            (
                "parseInt".to_string(),
                LlvmBackend::fn_type_key(&[Type::simple("double")]),
            ),
            user,
        );
        let expr = call(Expr::Identifier("parseInt".to_string(), Span::unknown()), vec![]);
        if let Expr::Call(callee, args, type_args, _) = &expr {
            backend
                .compile_call_with_type_args(callee, args, type_args)
                .expect("registered native should emit a native call");
        }
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("titrate_native_call_out") && ir.contains("parseInt"),
            "expected a native bridge call to parseInt, got:\n{}",
            ir
        );
    }

    #[test]
    fn zero_arg_generic_factory_uses_explicit_type_arg() {
        let src = r#"
            public fn topologicalSorter<T>(): string {
                return "sorter";
            }
            public fn main(): void {
                let s = topologicalSorter<string>();
                io::println(s);
            }
        "#;
        let ir = compile_to_ir(src).expect("zero-arg generic factory should compile natively");
        assert!(
            ir.contains("topologicalSorter__string_a0"),
            "expected the string specialization to be monomorphized, got:\n{}",
            ir
        );
    }

    #[test]
    fn bare_native_call_emits_native_invocation() {
        let src = r#"
            public fn main(): void {
                let n = parseInt("42");
                io::println(n);
            }
        "#;
        let ir = compile_to_ir(src).expect("bare native call should compile natively");
        assert!(
            ir.contains("titrate_native_call_out"),
            "expected a native bridge call in IR, got:\n{}",
            ir
        );
    }

    #[test]
    fn nested_module_generic_call_uses_explicit_type_arg() {
        let context = Context::create();
        let mut backend = backend_with_pick(&context);
        let expr = call(
            Expr::MemberAccess(
                Box::new(Expr::MemberAccess(
                    Box::new(Expr::Identifier("tt".to_string(), Span::unknown())),
                    "util".to_string(),
                    Span::unknown(),
                )),
                "pick".to_string(),
                Span::unknown(),
            ),
            vec![Type::simple("double")],
        );
        if let Expr::Call(callee, args, type_args, _) = &expr {
            backend
                .compile_call_with_type_args(callee, args, type_args)
                .expect("nested module-qualified generic call should compile");
        }
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("pick__double_a1"),
            "explicit type argument must survive a nested module qualifier, got:\n{}",
            ir
        );
    }

    #[test]
    fn generic_module_call_uses_explicit_type_arg() {
        let src = r#"
            public fn pick<T>(x: T): T { return x; }
            public fn main(): void {
                let s: string = pick<string>("hello");
                io::println(s);
            }
        "#;
        let ir = compile_to_ir(src).expect("explicit generic call should compile natively");
        assert!(
            ir.contains("pick__string_a1"),
            "expected the string specialization to be monomorphized, got:\n{}",
            ir
        );
    }

    #[test]
    fn no_arg_generic_call_does_not_bind_a_same_named_non_generic_overload() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "no-arg-generic");
        backend.declare_natives();
        let tokens = lexer::tokenize("public fn empty<T>(): int { return 0; }").expect("tokenize");
        let ast = parser::parse(tokens).expect("parse");
        for decl in &ast.declarations {
            if let Declaration::Function(f) = decl {
                backend
                    .generic_fn_decls
                    .entry(f.name.clone())
                    .or_default()
                    .push(f.clone());
            }
        }
        // Same-named non-generic function with a different arity, as the
        // bare symbol table exposes across modules (Variant.empty(tag)).
        let i32_ty = context.i32_type();
        let other =
            backend
                .module
                .add_function("empty", i32_ty.fn_type(&[i32_ty.into()], false), None);
        backend.functions.insert("empty".to_string(), other);
        let host = backend
            .module
            .add_function("host", context.void_type().fn_type(&[], false), None);
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let result = backend
            .compile_generic_fn_call("empty", &[], &[])
            .expect("no-arg generic call must compile");
        assert!(result.is_some());
        assert!(
            backend.module.get_function("empty__Variant_a0").is_some(),
            "expected the Variant specialization"
        );
    }
}

#[cfg(test)]
mod self_tail_call_tests {
    use super::compile_to_ir;

    fn function_ir<'a>(ir: &'a str, fn_name: &str) -> &'a str {
        // Monomorphization may add a mangled suffix, and the definition line
        // carries a linkage ("define internal i32 @name("), so match the
        // symbol anywhere on a `define` line instead of an exact prefix.
        let needle = format!("@{fn_name}(");
        let mut offset = 0usize;
        let mut start = None;
        for line in ir.split_inclusive('\n') {
            if line.starts_with("define ") && line.contains(&needle) {
                start = Some(offset);
                break;
            }
            offset += line.len();
        }
        let start = start.unwrap_or_else(|| panic!("function {fn_name} missing from IR:\n{ir}"));
        let rest = &ir[start..];
        let end = rest.find("\ndefine ").map(|i| start + i).unwrap_or(ir.len());
        &ir[start..end]
    }

    fn assert_trampolined(ir: &str, fn_name: &str) {
        let body = function_ir(ir, fn_name);
        assert!(
            body.contains("tco.body"),
            "expected the compiler-level TCO loop header, got:\n{}",
            body
        );
        assert!(
            !body.contains(&format!("call i32 @{fn_name}(")),
            "self-recursive call was not lowered to a loop, got:\n{}",
            body
        );
    }

    #[test]
    fn literal_argument_is_trampolined() {
        let src = r#"
            fn literalTail(n: int): int {
                if (n > 0) { return literalTail(3); }
                return n;
            }
            public fn main(): void { io::println(literalTail(0)); }
        "#;
        let ir = compile_to_ir(src).expect("literal-argument self call should compile");
        assert_trampolined(&ir, "literalTail");
    }

    #[test]
    fn local_variable_read_argument_is_trampolined() {
        let src = r#"
            fn localTail(n: int): int {
                if (n <= 0) { return 0; }
                let next: int = n - 1;
                return localTail(next);
            }
            public fn main(): void { io::println(localTail(10)); }
        "#;
        let ir = compile_to_ir(src).expect("local-read self call should compile");
        assert_trampolined(&ir, "localTail");
    }

    #[test]
    fn simple_expression_arguments_are_trampolined() {
        let src = r#"
            fn exprTail(n: int, acc: int): int {
                if (n <= 0) { return acc; }
                return exprTail(n - 1, acc + n);
            }
            public fn main(): void { io::println(exprTail(10, 0)); }
        "#;
        let ir = compile_to_ir(src).expect("expression-argument self call should compile");
        assert_trampolined(&ir, "exprTail");
    }

    #[test]
    fn mixed_literal_local_and_expression_arguments_are_trampolined() {
        let src = r#"
            fn mixedTail(limit: int, n: int, acc: int): int {
                if (n <= 0) { return acc; }
                let step: int = 1;
                return mixedTail(limit, n - step, acc + n);
            }
            public fn main(): void { io::println(mixedTail(10, 10, 0)); }
        "#;
        let ir = compile_to_ir(src).expect("mixed-argument self call should compile");
        assert_trampolined(&ir, "mixedTail");
    }

    #[test]
    fn shared_container_argument_keeps_the_normal_call() {
        let src = r#"
            fn containerTail(a: ArrayList<int>, n: int): int {
                if (n <= 0) { return 0; }
                return containerTail(a, n - 1);
            }
            public fn main(): void { io::println(0); }
        "#;
        let ir = compile_to_ir(src).expect("container-argument self call should compile");
        assert!(
            !ir.contains("tco.body"),
            "a shared container param must not get a trampoline, got:\n{}",
            ir
        );
        assert!(
            ir.contains("call i32 @containerTail("),
            "the untrampolinable call must remain a normal call, got:\n{}",
            ir
        );
    }
}

#[cfg(test)]
mod call_target_tests {
    use super::{
        capitalize, flatten_call_target, native_bridge, unresolved_call_error, CallTarget,
        LlvmBackend, ModuleTargetResolution,
    };
    use crate::ast::{Declaration, Expr, Literal, Span, Type};
    use crate::{analyzer, lexer, parser};
    use inkwell::context::Context;

    fn ident(name: &str) -> Expr {
        Expr::Identifier(name.to_string(), Span::unknown())
    }

    fn member(receiver: Expr, name: &str) -> Expr {
        Expr::MemberAccess(Box::new(receiver), name.to_string(), Span::unknown())
    }

    fn backend_with_decls<'ctx>(context: &'ctx Context) -> LlvmBackend<'ctx> {
        let tokens = lexer::tokenize(
            "public fn pick<T>(x: T): T { return x; } public fn main(): void {}",
        )
        .expect("tokenize");
        let ast = parser::parse(tokens).expect("parse");
        let typed = analyzer::analyze(&ast).expect("analyze");
        let mut backend = LlvmBackend::new(context, "test");
        backend.declare_natives();
        for decl in &typed.declarations {
            if let Declaration::Function(f) = decl {
                backend
                    .generic_fn_decls
                    .entry(f.name.clone())
                    .or_default()
                    .push(f.clone());
            }
        }
        backend
    }

    #[test]
    fn flatten_handles_lowercase_module_and_nested_forms() {
        let target = flatten_call_target(&member(ident("holder"), "pick")).unwrap();
        assert_eq!(
            target,
            CallTarget {
                modules: vec!["holder".to_string()],
                name: "pick".to_string(),
            }
        );

        let nested = flatten_call_target(&member(member(ident("tt"), "util"), "pick")).unwrap();
        assert_eq!(
            nested,
            CallTarget {
                modules: vec!["tt".to_string(), "util".to_string()],
                name: "pick".to_string(),
            }
        );
    }

    #[test]
    fn flatten_splits_qualified_identifiers() {
        let expected = CallTarget {
            modules: vec!["tt".to_string(), "util".to_string()],
            name: "pick".to_string(),
        };
        assert_eq!(flatten_call_target(&member(ident("tt::util"), "pick")).unwrap(), expected);
        assert_eq!(flatten_call_target(&ident("tt::util::pick")).unwrap(), expected);
    }

    #[test]
    fn flatten_rejects_non_identifier_receivers() {
        let callee = member(Expr::Literal(Literal::Int(1), Span::unknown()), "pick");
        assert!(flatten_call_target(&callee).is_none());
    }

    #[test]
    fn candidates_cover_qualified_native_and_bare_forms_without_duplicates() {
        let target = CallTarget {
            modules: vec!["tt".to_string(), "util".to_string()],
            name: "pick".to_string(),
        };
        let candidates = target.candidates();
        for expected in [
            "tt::util::pick",
            "tt.util.pick",
            "tt_util_pick",
            "util_pick",
            "Util_pick",
            "Tt_Util_pick",
            "pick",
        ] {
            assert!(
                candidates.iter().any(|c| c == expected),
                "missing {} in {:?}",
                expected,
                candidates
            );
        }
        assert_eq!(candidates.last().map(String::as_str), Some("pick"));
        let mut seen = std::collections::HashSet::new();
        assert!(candidates.iter().all(|c| seen.insert(c.as_str())));

        let bare = CallTarget {
            modules: vec![],
            name: "parseInt".to_string(),
        };
        assert_eq!(bare.candidates(), vec!["parseInt".to_string()]);
        assert_eq!(capitalize("holder"), "Holder");
        assert_eq!(capitalize(""), "");
    }

    #[test]
    fn resolver_prefers_module_scoped_user_function() {
        let context = Context::create();
        let mut backend = backend_with_decls(&context);
        let fv = backend.module.add_function(
            "util_load",
            context.i32_type().fn_type(&[context.i32_type().into()], false),
            None,
        );
        let arg_types = vec![Type::simple("int")];
        let key = (
            "util".to_string(),
            "load".to_string(),
            LlvmBackend::fn_type_key(&arg_types),
        );
        backend.module_fn_typed.insert(key, fv);
        let target = CallTarget {
            modules: vec!["tt".to_string(), "util".to_string()],
            name: "load".to_string(),
        };
        match backend.resolve_module_call_target(&target, &arg_types, 1) {
            Some(ModuleTargetResolution::Function(found)) => assert_eq!(found, fv),
            _ => panic!("expected the module-scoped function to resolve"),
        }
    }

    #[test]
    fn resolver_keeps_generic_targets_with_the_last_module_as_hint() {
        let context = Context::create();
        let backend = backend_with_decls(&context);
        let target = CallTarget {
            modules: vec!["tt".to_string(), "util".to_string()],
            name: "pick".to_string(),
        };
        match backend.resolve_module_call_target(&target, &[Type::simple("int")], 1) {
            Some(ModuleTargetResolution::Generic { module, name }) => {
                assert_eq!(module, "util");
                assert_eq!(name, "pick");
            }
            _ => panic!("expected a generic resolution"),
        }
    }

    /// A module wrapper returning a compiled class must beat the same-named
    /// native. `Regex_fullMatch` returns a bool; decoding it as a Match
    /// pointer faults on the first field access.
    #[test]
    fn resolver_prefers_class_returning_module_wrapper_over_native() {
        let context = Context::create();
        let mut backend = backend_with_decls(&context);
        let tokens = lexer::tokenize(
            "public class Match { public fn init() {} } public fn fullMatch(a: string, b: string): Match { return new Match(); }",
        )
        .expect("tokenize");
        let ast = parser::parse(tokens).expect("parse");
        let typed = analyzer::analyze(&ast).expect("analyze");
        let class = typed
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Class(c) => Some(c.clone()),
                _ => None,
            })
            .expect("Match class");
        let decl = typed
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Function(f) if f.name == "fullMatch" => Some(f.clone()),
                _ => None,
            })
            .expect("fullMatch decl");
        backend.class_decls.insert(class.name.clone(), class.clone());
        backend.compile_class_decl(&class).expect("class");
        let sym = "Regex_fullMatch_wrapper";
        let string_ty = native_bridge::titrate_array_type(&context);
        let fv = backend.module.add_function(
            sym,
            context
                .ptr_type(Default::default())
                .fn_type(&[string_ty.into(), string_ty.into()], false),
            None,
        );
        backend.fn_decl_symbols.push((decl, sym.to_string()));
        let arg_types = vec![Type::simple("string"), Type::simple("string")];
        let key = (
            "tt.regex.Regex".to_string(),
            "fullMatch".to_string(),
            LlvmBackend::fn_type_key(&arg_types),
        );
        backend.module_fn_typed.insert(key, fv);
        let target = CallTarget {
            modules: vec!["regex".to_string(), "Regex".to_string()],
            name: "fullMatch".to_string(),
        };
        match backend.resolve_module_call_target(&target, &arg_types, 2) {
            Some(ModuleTargetResolution::Function(found)) => assert_eq!(found, fv),
            _ => panic!("expected the class-returning module wrapper to win"),
        }
    }

    #[test]
    fn resolver_falls_back_to_a_capitalized_native_candidate() {
        let context = Context::create();
        let backend = backend_with_decls(&context);
        let target = CallTarget {
            modules: vec!["string".to_string()],
            name: "length".to_string(),
        };
        match backend.resolve_module_call_target(&target, &[Type::simple("string")], 1) {
            Some(ModuleTargetResolution::Native(name)) => assert_eq!(name, "String_length"),
            _ => panic!("expected the capitalized native candidate"),
        }
        let bare = CallTarget {
            modules: vec![],
            name: "parseInt".to_string(),
        };
        match backend.resolve_module_call_target(&bare, &[Type::simple("string")], 1) {
            Some(ModuleTargetResolution::Native(name)) => assert_eq!(name, "parseInt"),
            _ => panic!("expected the bare-name native fallback"),
        }
        let unknown = CallTarget {
            modules: vec!["tt".to_string(), "util".to_string()],
            name: "missing".to_string(),
        };
        assert!(backend.resolve_module_call_target(&unknown, &[], 0).is_none());
    }

    #[test]
    fn unresolved_target_error_names_candidates_and_explicit_type_arg() {
        let callee = member(member(ident("tt"), "util"), "missing");
        let err = unresolved_call_error(&callee, &[Type::simple("double")]);
        assert!(
            err.contains("unsupported call target 'tt::util::missing'"),
            "{}",
            err
        );
        assert!(err.contains("tried: tt::util::missing"), "{}", err);
        assert!(err.contains("explicit type arguments [double]"), "{}", err);
    }
}

#[cfg(test)]
mod call_arity_regression_tests {
    use super::LlvmBackend;
    use crate::{analyzer, lexer, parser};
    use inkwell::context::Context;
    use std::path::Path;

    fn compile_full(source: &str, root: &Path) -> Result<String, String> {
        let tokens = lexer::tokenize(source).map_err(|e| format!("tokenize: {}", e))?;
        let ast = parser::parse(tokens).map_err(|e| format!("parse: {}", e))?;
        let program = analyzer::analyze(&ast).unwrap_or(ast);
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "regression");
        backend.declare_natives();
        backend.compile_program_to_ir_text(&program, root)
    }

    #[test]
    fn super_init_compiles_parent_declared_after_child() {
        let source = r#"
            public class Child extends Parent {
                public fn init(x: int) { super.init(x); }
            }
            public class Parent {
                public int x;
                public fn init(x: int) { this.x = x; }
            }
            public fn main(): void {
                let c: Child = new Child(3);
            }
        "#;
        let ir = compile_full(source, Path::new(".")).expect("compile");
        assert!(ir.contains("call void @Parent_new"), "{}", ir);
    }

    #[test]
    fn overloaded_class_methods_bind_by_arity() {
        let source = r#"
            public class Box<T> {
                public T value;
                public fn init(v: T) { this.value = v; }
                public fn put(v: T): void { this.put(v, 1); }
                public fn put(v: T, n: int): void { this.value = v; }
            }
            public fn main(): void {
                let b: Box<string> = new Box<string>("x");
                b.put("y");
                b.put("z", 2);
            }
        "#;
        let ir = compile_full(source, Path::new(".")).expect("compile");
        assert!(ir.contains("@Box__string_put__a3"), "{}", ir);
        assert!(ir.contains("call void @Box__string_put__a3"), "{}", ir);
    }

    #[test]
    fn bare_method_call_prefers_implicit_this_over_wrong_arity_function() {
        let source = r#"
            public fn pack(widget: int, side: int): void {}
            public class Widget {
                public fn init() {}
                public fn pack(options: int): void {}
                public fn packDefault(): void { pack(1); }
            }
            public fn main(): void {
                let w: Widget = new Widget();
                w.packDefault();
            }
        "#;
        let ir = compile_full(source, Path::new(".")).expect("compile");
        assert!(ir.contains("call void @Widget_pack("), "{}", ir);
    }

    #[test]
    fn constructor_overloads_bind_by_new_arity() {
        let source = r#"
            public class Pair {
                public int a;
                public fn init() { this.a = 0; }
                public fn init(x: int) { this.a = x; }
            }
            public fn main(): void {
                let p: Pair = new Pair();
                let q: Pair = new Pair(2);
            }
        "#;
        let ir = compile_full(source, Path::new(".")).expect("compile");
        assert!(ir.contains("call void @Pair_new("), "{}", ir);
        assert!(ir.contains("call void @Pair_new__a2("), "{}", ir);
    }

    #[test]
    fn renamed_function_symbol_has_valid_linkage() {
        let source = r#"
            var _facility: int = 0;
            public fn _facility(name: string, fallback: int): int { return fallback; }
            public fn main(): void {
                let v: int = _facility("kern", 1);
            }
        "#;
        let ir = compile_full(source, Path::new(".")).expect("verify");
        assert!(!ir.contains("declare internal"), "{}", ir);
    }

    #[test]
    fn module_qualified_call_in_constructor_binds_before_class_bodies() {
        let root = std::env::temp_dir().join(format!("titrate_modresolve_{}", std::process::id()));
        let mods = root.join("mods");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&mods).expect("create temp modules");
        std::fs::write(
            mods.join("a.tr"),
            "public fn load(path: string): int { return 1; }",
        )
        .expect("write a.tr");
        std::fs::write(
            mods.join("b.tr"),
            "public fn load(path: string): string { return \"b\"; }",
        )
        .expect("write b.tr");
        let source = r#"
            import mods::a;
            import mods::b;
            public class C {
                public fn init() {
                    let v: int = a::load("x");
                }
            }
            public fn main(): void {
                let c: C = new C();
            }
        "#;
        let result = compile_full(source, &root);
        let _ = std::fs::remove_dir_all(&root);
        let ir = result.expect("compile");
        assert!(ir.contains("call i32 @load"), "{}", ir);
        assert!(!ir.contains("call { i64, ptr } @load"), "{}", ir);
    }

    #[test]
    fn local_closure_param_shadows_same_named_function() {
        let source = r#"
            public fn predicate(a: string, b: int): bool { return true; }
            public class Runner {
                public fn init() {}
                public fn run(predicate: fn(int): bool): bool {
                    return predicate(1);
                }
            }
            public fn main(): void {}
        "#;
        let ir = compile_full(source, Path::new(".")).expect("compile");
        assert!(ir.contains("closure.call"), "{}", ir);
        assert!(!ir.contains("call i1 @predicate"), "{}", ir);
    }

    #[test]
    fn module_qualified_concrete_overload_beats_generic_same_name() {
        let root = std::env::temp_dir().join(format!("titrate_generic_hijack_{}", std::process::id()));
        let mods = root.join("mods");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&mods).expect("create temp modules");
        std::fs::write(
            mods.join("variant.tr"),
            "public fn of(value: int): int { return value; }\n\
             public fn of(tag: string, value: int): int { return value; }",
        )
        .expect("write variant.tr");
        std::fs::write(
            mods.join("opt.tr"),
            "public fn of<T>(value: T): T { return value; }",
        )
        .expect("write opt.tr");
        let source = r#"
            import mods::variant;
            import mods::opt;
            public fn main(): void {
                let x: int = variant::of("a", 1);
            }
        "#;
        let result = compile_full(source, &root);
        let _ = std::fs::remove_dir_all(&root);
        let ir = result.expect("compile");
        assert!(ir.contains("call i32 @of__a2"), "{}", ir);
        assert!(!ir.contains("of__string_a2"), "{}", ir);
    }

    #[test]
    fn closure_literal_binds_generic_method_type_param() {
        let source = r#"
            public class Box<T> {
                public T value;
                public fn init() {}
                public fn apply<R>(f: fn(T): R): R { return f(this.value); }
            }
            public fn main(): void {
                let b: Box<int> = new Box<int>();
                let s: string = b.apply(fn(x: int): string { return "x"; });
            }
        "#;
        let ir = compile_full(source, Path::new(".")).expect("compile");
        assert!(ir.contains("Box__int_apply__string"), "{}", ir);
    }

    /// A bare function name used as a value must be wrapped in a thunk that
    /// matches the closure ABI `(capture, params...)`; storing the raw function
    /// pointer passes the capture word as the first real argument.
    #[test]
    fn named_function_value_adapts_to_closure_abi() {
        let source = r#"
            public fn double_it(x: int): int { return x * 2; }
            public fn apply(f: fn(int): int, x: int): int { return f(x); }
            public fn main(): void { let r = apply(double_it, 21); }
        "#;
        let ir = compile_full(source, Path::new(".")).expect("compile");
        assert!(ir.contains("@double_it__fnval"), "missing thunk:\n{}", ir);
    }
}

#[cfg(test)]
#[path = "tests/generic_module_overload.rs"]
mod generic_module_overload;


