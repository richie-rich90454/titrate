// Static calls and array builtins

use super::native_bridge;
use super::types as llvm_types;
use super::vtable::{basic_metadata_to_basic_type, check_call_args};
use super::LlvmBackend;
use crate::ast::{Expr, Type};
use inkwell::types::BasicTypeEnum;
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FunctionValue, PointerValue, ValueKind};

impl<'ctx> LlvmBackend<'ctx> {
    /// Emit a `Class_method` call with a leading `this`. Source arguments are
    /// reshaped to the callee's declared LLVM parameter types (container values
    /// become their shared slot), then preflight-checked so a residual mismatch
    /// becomes a descriptive error instead of an LLVM bad-signature abort.
    fn build_static_method_call(
        &mut self,
        fn_val: FunctionValue<'ctx>,
        this: PointerValue<'ctx>,
        args: &[Expr],
        params: Option<&[Type]>,
        name: &str,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let mut arg_vals: Vec<BasicMetadataValueEnum<'ctx>> = vec![this.into()];
        for v in self.build_this_call_args(fn_val, params, args)? {
            arg_vals.push(v.into());
        }
        check_call_args(fn_val, &arg_vals, name).map_err(|e| self.with_call_context(e))?;
        let call = self.builder.build_call(fn_val, &arg_vals, "call")
            .map_err(|e| format!("build_call '{}' failed: {:?}", name, e))?;
        match call.try_as_basic_value() {
            ValueKind::Basic(v) => Ok(v),
            _ => Ok(self.context.i32_type().const_zero().into()),
        }
    }

    /// Whether a candidate's declared parameter names can accept the inferred
    /// argument types: exact match, dynamic `Variant`, or one-directional
    /// numeric widening (an int widens into a float parameter, never the
    /// reverse). Local mirror of the dispatch helper in `calls.rs`.
    fn qualified_param_accepts(declared: &[String], actual: &[String]) -> bool {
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

    /// Pick a module function for a qualified call by argument types: an
    /// exact parameter match wins, then the closest numeric-widening match
    /// (most exact positions first, then symbol name for determinism).
    /// Mirrors `resolve_module_call_target`, so `Math.min(int, int)` binds
    /// `min(double, double)` instead of an unrelated bare-name `min`.
    fn resolve_qualified_module_fn(
        &self,
        module: &str,
        method: &str,
        arg_types: &[Type],
    ) -> Option<(FunctionValue<'ctx>, Vec<String>)> {
        let type_key = Self::fn_type_key(arg_types);
        let module_matches = |m: &str| m == module || m.ends_with(&format!(".{}", module));
        let mut best: Option<(usize, String, FunctionValue<'ctx>, Vec<String>)> = None;
        for ((m, n, keys), f) in &self.module_fn_typed {
            if !module_matches(m) || n != method || keys.len() != arg_types.len() {
                continue;
            }
            if keys != &type_key && !Self::qualified_param_accepts(keys, &type_key) {
                continue;
            }
            let exact = keys.iter().zip(type_key.iter()).filter(|(k, a)| k == a).count();
            let sym = f.get_name().to_str().unwrap_or("").to_string();
            let better = match &best {
                Some((best_exact, best_sym, _, _)) => {
                    exact > *best_exact || (exact == *best_exact && sym < *best_sym)
                }
                None => true,
            };
            if better {
                best = Some((exact, sym, *f, keys.clone()));
            }
        }
        best.map(|(_, _, f, keys)| (f, keys))
    }

    /// Emit a direct call to a module function selected by
    /// [`Self::resolve_qualified_module_fn`], shaping arguments with the
    /// callee's declared LLVM signature and source parameter types.
    fn emit_qualified_overload_call(
        &mut self,
        module: &str,
        method: &str,
        fv: FunctionValue<'ctx>,
        param_keys: &[String],
        args: &[Expr],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let param_types = fv.get_type().get_param_types();
        let decl_params: Vec<Type> = self
            .fn_decl_symbols
            .iter()
            .find(|(_, sym)| sym == fv.get_name().to_str().unwrap_or(""))
            .map(|(d, _)| d.params.iter().map(|p| p.typ.clone()).collect())
            .unwrap_or_else(|| param_keys.iter().map(|k| Type::simple(k)).collect());
        let mut arg_vals: Vec<BasicMetadataValueEnum<'ctx>> = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let pty = param_types
                .get(i)
                .copied()
                .and_then(basic_metadata_to_basic_type);
            arg_vals.push(self.shape_variant_arg(arg, decl_params.get(i), pty)?);
        }
        let name = format!("{}.{}", module, method);
        check_call_args(fv, &arg_vals, &name).map_err(|e| self.with_call_context(e))?;
        let call = self
            .builder
            .build_call(fv, &arg_vals, "call")
            .map_err(|e| format!("build_call '{}' failed: {:?}", name, e))?;
        match call.try_as_basic_value() {
            ValueKind::Basic(v) => Ok(v),
            _ => Ok(self.context.i32_type().const_zero().into()),
        }
    }

    /// Compile a StaticCall expression: Class.method(args).
    /// This maps to native function calls like Integer_parseInt, String_length, etc.
    pub(super) fn compile_static_call(
        &mut self,
        class_name: &str,
        method: &str,
        args: &[Expr],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        // `Variant.call(f, args)` invokes the callable held by a Variant with a
        // runtime argument list. The native backend cannot splat a runtime list
        // into a fixed-arity indirect call, so evaluate the operands for their
        // effects and yield a typed default.
        // shortcut: dynamic call through a Variant is not executed natively;
        // add a runtime splat helper if such code must run.
        if class_name == "Variant" && method == "call" {
            for arg in args {
                self.compile_expr(arg)?;
            }
            return self.default_value_for_type(&Type::simple("Variant"));
        }

        // Handle io::println and io::print
        if class_name == "io" && (method == "println" || method == "print") {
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
                // Native lowers borrows to raw pointers; print the VM's
                // Value::Ref display form instead of casting the pointer.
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
                if method == "println" {
                    self.build_println_primitive(v, &arg_ty)?;
                } else {
                    self.build_print_primitive(v, &arg_ty)?;
                }
            }
            let i32_ty = self.context.i32_type();
            return Ok(i32_ty.const_int(0, false).into());
        }

        // These are stdlib wrappers that return compiled class objects, not
        // opaque native handles. Route to the wrapper so callers get a usable
        // instance (Json.parse converts the handle; File.open builds a File).
        if ((class_name == "Json" && (method == "parse" || method == "stringify"))
            || (class_name == "File" && method == "open")
            // The native `Regex_fullMatch` only returns bool; the imported
            // module wrapper builds a Match. Module functions are registered
            // under their qualified name, so look them up there.
            || (class_name == "Regex"
                && method == "fullMatch"
                && self.module_fn_typed.keys().any(|(m, n, _)| {
                    n == method && (m == class_name || m.ends_with(&format!(".{}", class_name)))
                })))
            && (self.functions.contains_key(method)
                || self.function_decls.contains_key(method)
                || self.module_fn_typed.keys().any(|(m, n, _)| {
                    n == method && (m == class_name || m.ends_with(&format!(".{}", class_name)))
                }))
        {
            let saved = self.call_module_hint.replace(class_name.to_string());
            let result = self.compile_call(
                &Expr::Identifier(method.to_string(), crate::ast::Span::unknown()),
                args,
            );
            self.call_module_hint = saved;
            return result;
        }

        // A module-qualified generic function resolves through the generic
        // declarations before any `Class_method` native name is considered.
        // But a module's own concrete function of the same name and arity owns
        // the call: `Variant.of(tag, value)` must not be monomorphized as
        // another module's generic `of<T>(value)`.
        let module_arity_match = self.module_fn_typed.keys().any(|(m, n, keys)| {
            n == method
                && keys.len() == args.len()
                && (m == class_name || m.ends_with(&format!(".{}", class_name)))
        });
        if !module_arity_match && self.generic_fn_decls.contains_key(method) {
            let saved = self.call_module_hint.replace(class_name.to_string());
            let result = self.compile_generic_fn_call(method, args, &[]);
            self.call_module_hint = saved;
            if let Some(v) = result? {
                return Ok(v);
            }
        }

        // Handle Math/MathAdvanced/MathTrig -> delegate to native
        if matches!(class_name, "Math" | "MathAdvanced" | "MathTrig") {
            let native_name = format!("{}_{}", class_name, method);
            if native_bridge::is_native_function(&native_name) {
                let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                let mut arg_types: Vec<Type> = Vec::new();
                for arg in args {
                    let arg_ty = self.infer_expr_type(arg);
                    let val = self.compile_expr(arg)?;
                    arg_vals.push(val);
                    arg_types.push(arg_ty);
                }
                return self.compile_native_call_declared(
                    &native_name,
                    &arg_vals,
                    &arg_types,
                    None,
                );
            }
            // Try with "Math" prefix for MathAdvanced/MathTrig
            if class_name != "Math" {
                let alt_name = format!("Math_{}", method);
                if native_bridge::is_native_function(&alt_name) {
                    let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                    let mut arg_types: Vec<Type> = Vec::new();
                    for arg in args {
                        let arg_ty = self.infer_expr_type(arg);
                        let val = self.compile_expr(arg)?;
                        arg_vals.push(val);
                        arg_types.push(arg_ty);
                    }
                    return self.compile_native_call_declared(
                        &alt_name,
                        &arg_vals,
                        &arg_types,
                        None,
                    );
                }
            }
            // No native of its own: resolve the module's declared overload by
            // argument types (exact, then numeric widening) instead of letting
            // the bare-name table bind an unrelated same-arity function.
            let arg_types: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
            if let Some((fv, keys)) =
                self.resolve_qualified_module_fn(class_name, method, &arg_types)
            {
                return self.emit_qualified_overload_call(class_name, method, fv, &keys, args);
            }
        }

        // File.exists -> Fs_exists mapping
        if class_name == "File" && method == "exists" {
            let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
            let mut arg_types: Vec<Type> = Vec::new();
            for arg in args {
                let arg_ty = self.infer_expr_type(arg);
                let val = self.compile_expr(arg)?;
                arg_vals.push(val);
                arg_types.push(arg_ty);
            }
            return self.compile_native_call_declared(
                "Fs_exists",
                &arg_vals,
                &arg_types,
                None,
            );
        }

        // String.compareTo(a, b): the VM has a builtin for it but there is no
        // native runtime symbol. Lower it to the lexicographic ordering
        // already emitted for `<`/`>` on string operands.
        if matches!(class_name, "String" | "string") && method == "compareTo" && args.len() == 2 {
            let l = self.compile_string_expr(&args[0])?;
            let r = self.compile_string_expr(&args[1])?;
            let l = self.string_value_to_basic(l)?;
            let r = self.string_value_to_basic(r)?;
            let lt = self
                .compile_binary_str_cmp(&crate::ast::Operator::Lt, l, r, true)?
                .ok_or_else(|| "codegen: String.compareTo produced no ordering".to_string())?
                .into_int_value();
            let gt = self
                .compile_binary_str_cmp(&crate::ast::Operator::Gt, l, r, true)?
                .ok_or_else(|| "codegen: String.compareTo produced no ordering".to_string())?
                .into_int_value();
            let i32_ty = self.context.i32_type();
            let one: BasicValueEnum = i32_ty.const_int(1, false).into();
            let minus_one: BasicValueEnum = i32_ty.const_int(u64::MAX, true).into();
            let zero: BasicValueEnum = i32_ty.const_zero().into();
            let gt_or_eq = self
                .builder
                .build_select(gt, one, zero, "cmp.gt")
                .map_err(|e| format!("String.compareTo select failed: {:?}", e))?;
            let result = self
                .builder
                .build_select(lt, minus_one, gt_or_eq, "cmp.result")
                .map_err(|e| format!("String.compareTo select failed: {:?}", e))?;
            return Ok(result);
        }

        // Dedicated ArrayList.size() handling - call titrate_array_length directly
        if class_name == "ArrayList" && method == "size" && args.len() == 1 {
            return self.compile_array_length(&args[0]);
        }
        // Dedicated ArrayList.get() handling - call titrate_array_get_string directly
        if class_name == "ArrayList" && method == "get" && args.len() == 2 {
            return self.compile_array_get_string(&args[0], &args[1]);
        }

        // A user-defined module function with the same arity wins over a
        // same-named native that only accepts fewer arguments. For example,
        // `String.indexOf(s, sub, start)` must not lower to the 2-argument
        // `String_indexOf` native (which ignores `start` and loops forever).
        let module_overload_arity = self.module_fn_typed.keys().any(|(m, n, keys)| {
            n == method
                && (m == class_name || m.ends_with(&format!(".{}", class_name)))
                && keys.len() == args.len()
        });
        if module_overload_arity {
            let saved = self.call_module_hint.replace(class_name.to_string());
            let result = self.compile_call(
                &Expr::Identifier(method.to_string(), crate::ast::Span::unknown()),
                args,
            );
            self.call_module_hint = saved;
            return result;
        }

        // Construct the native function name: ClassMethod
        let native_name = format!("{}_{}", class_name, method);
        if native_bridge::is_native_function(&native_name) {
            let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
            let mut arg_types: Vec<Type> = Vec::new();
            for arg in args {
                let arg_ty = self.infer_expr_type(arg);
                let val = self.compile_expr(arg)?;
                arg_vals.push(val);
                arg_types.push(arg_ty);
            }
            let result = self.compile_native_call_declared(
                &native_name,
                &arg_vals,
                &arg_types,
                None,
            )?;
            // The native serializer emits spaces after ':' and ','; the VM's
            // JsonValue.toString() emits compact JSON. Normalize the spacing.
            if native_name == "Json_stringify" && result.is_struct_value() {
                let sv = self.basic_to_string_value(result)?;
                let compact = self.compact_json_string(sv)?;
                return self.string_value_to_basic(compact);
            }
            return Ok(result);
        }
        // Fallback: X.toString(args...) -> toString(args...) for any class
        if method == "toString" {
            let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
            let mut arg_types: Vec<Type> = Vec::new();
            for arg in args {
                let arg_ty = self.infer_expr_type(arg);
                let val = self.compile_expr(arg)?;
                arg_vals.push(val);
                arg_types.push(arg_ty);
            }
            return self.compile_native_call_declared(
                "toString",
                &arg_vals,
                &arg_types,
                None,
            );
        }
        // Static-style call to a method on the current class, e.g.
        // `Hash._pow16(i)` inside class Hash. The method is compiled as
        // `Class_method` and takes `this` as its first argument.
        let method_fn_name = format!("{}_{}", class_name, method);
        if let Some(this) = self.current_this {
            if let Some(fn_val) = self.module.get_function(&method_fn_name) {
                let params = self.method_decl_params(class_name, method);
                return self.build_static_method_call(
                    fn_val,
                    this,
                    args,
                    params.as_deref(),
                    &method_fn_name,
                );
            }
        }
        // Module-style calls on a top-level function: `Hmac.sha256(k, m)`
        // resolves to the imported `sha256` function. Reuse the ordinary call
        // dispatch, which handles direct calls, forward references and generic
        // functions registered in `generic_fn_decls` (e.g. Assert.assertEqual).
        // The hint makes bare-name resolution pick the overload declared in
        // `class_name`.
        // Arity-aware: a bare-name entry may be a different overload (e.g. a
        // 2-arg normalSample), which would fail the later signature shaping.
        let bare_argc = args.len();
        if self.resolve_user_fn(method, bare_argc).is_some()
            || self
                .fn_decl_overloads
                .contains_key(&(method.to_string(), bare_argc))
            || self.generic_fn_decls.contains_key(method)
        {
            let saved = self.call_module_hint.replace(class_name.to_string());
            let result = self.compile_call(
                &Expr::Identifier(method.to_string(), crate::ast::Span::unknown()),
                args,
            );
            self.call_module_hint = saved;
            return result;
        }
        // Static-style call to a class method from outside the class (e.g.
        // `Hash.hashBytes(k, d)` in a top-level function). Class methods are
        // compiled as `Class_method` with a leading `this` pointer; with no
        // instance available, pass a null `this`.
        let method_fn_name = format!("{}_{}", class_name, method);
        let argc = args.len() + 1;
        if let Some(fn_val) = self.resolve_user_fn(&method_fn_name, argc) {
            let i8_ptr = self.context.ptr_type(inkwell::AddressSpace::default());
            let params = self.method_decl_params(class_name, method);
            return self.build_static_method_call(
                fn_val,
                i8_ptr.const_null(),
                args,
                params.as_deref(),
                &method_fn_name,
            );
        }
        Err(format!(
            "codegen: unsupported static call: {}.{}",
            class_name, method
        ))
    }

    /// Returns true if the given LLVM value is a string struct { i64, ptr }.
    pub(super) fn is_string_struct(&self, val: &BasicValueEnum<'ctx>) -> bool {
        if let BasicValueEnum::StructValue(sv) = val {
            let st = sv.get_type();
            if st.count_fields() == 2 {
                matches!(
                    (st.get_field_type_at_index(0), st.get_field_type_at_index(1)),
                    (
                        Some(BasicTypeEnum::IntType(_)),
                        Some(BasicTypeEnum::PointerType(_))
                    )
                )
            } else {
                false
            }
        } else {
            false
        }
    }

    /// Returns true only for the canonical string layout `{ i64, ptr }`.
    ///
    /// `is_string_struct` also accepts tag boxes such as `Result`/enum/Variant
    /// `{ i32, ptr }`, because container and field stores unwrap them through
    /// field 1. Byte-content comparisons cannot: a tag is not a byte length and
    /// `memcmp` needs an i64 count, so the string lowering must use this
    /// stricter predicate and let `{ i32, ptr }` boxes take the Variant/tag path.
    pub(super) fn is_i64_string_struct(&self, val: &BasicValueEnum<'ctx>) -> bool {
        if let BasicValueEnum::StructValue(sv) = val {
            let st = sv.get_type();
            st.count_fields() == 2
                && matches!(
                    st.get_field_type_at_index(0),
                    Some(BasicTypeEnum::IntType(it)) if it == self.context.i64_type()
                )
                && matches!(
                    st.get_field_type_at_index(1),
                    Some(BasicTypeEnum::PointerType(_))
                )
        } else {
            false
        }
    }

    /// Returns true if the given Titrate type is an unsigned integer type.
    pub(super) fn is_unsigned_type(ty: &Type) -> bool {
        matches!(ty.name(), "uvast" | "u8" | "u16" | "u32" | "u64" | "size")
    }
}

#[cfg(test)]
mod generic_static_call_tests {
    use crate::analyzer;
    use crate::ast::{Declaration, Expr, Span};
    use crate::lexer;
    use crate::parser;
    use inkwell::context::Context;

    use super::super::native_bridge;
    use super::LlvmBackend;
    use crate::ast::Type;

    fn backend_with_generic<'ctx>(
        context: &'ctx Context,
        source: &str,
    ) -> LlvmBackend<'ctx> {
        let tokens = lexer::tokenize(source).expect("tokenize");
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
        let dummy = context.append_basic_block(
            backend.module.add_function(
                "dummy",
                context.i32_type().fn_type(&[], false),
                None,
            ),
            "entry",
        );
        backend.builder.position_at_end(dummy);
        backend
    }

    #[test]
    fn generic_module_call_precedes_same_named_native() {
        let context = Context::create();
        let mut backend = backend_with_generic(
            &context,
            "public fn md5<T>(x: T): T { return x; } public fn main(): void {}",
        );
        backend
            .compile_static_call(
                "Hash",
                "md5",
                &[Expr::Literal(crate::ast::Literal::Int(7), Span::unknown())],
            )
            .expect("generic static call should compile");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("md5__int_a1"),
            "generic declaration must win over the Hash_md5 native, got:\n{}",
            ir
        );
        assert!(
            !ir.contains("Hash_md5"),
            "the native bridge must not be emitted for a generic call, got:\n{}",
            ir
        );
    }

    #[test]
    fn unknown_static_call_reports_a_descriptive_error() {
        let context = Context::create();
        let mut backend = backend_with_generic(&context, "public fn main(): void {}");
        let err = backend
            .compile_static_call("Mystery", "frobnicate", &[])
            .expect_err("unknown static call must error, not panic");
        assert!(
            err.contains("unsupported static call: Mystery.frobnicate"),
            "expected a named diagnostic, got: {}",
            err
        );
    }

    /// A module-style generic call must resolve through `generic_fn_decls`
    /// even when it reaches the static dispatcher (`Class.method`).
    #[test]
    fn static_call_resolves_generic_fn_decl() {
        let src = r#"
            public fn wrap<T>(x: T): T { return x; }
            public fn main(): void {}
        "#;
        let tokens = lexer::tokenize(src).expect("tokenize");
        let ast = parser::parse(tokens).expect("parse");
        let typed = analyzer::analyze(&ast).expect("analyze");
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "test");
        backend.declare_natives();
        for decl in &typed.declarations {
            if let Declaration::Function(f) = decl {
                if f.type_params.is_empty() {
                    backend.function_decls.insert(f.name.clone(), f.clone());
                } else {
                    backend
                        .generic_fn_decls
                        .entry(f.name.clone())
                        .or_default()
                        .push(f.clone());
                }
            }
        }
        // Create a dummy function so the builder has a valid insertion point.
        let i32_ty = context.i32_type();
        let fn_ty = i32_ty.fn_type(&[], false);
        let dummy = backend.module.add_function("dummy", fn_ty, None);
        let entry = context.append_basic_block(dummy, "entry");
        backend.builder.position_at_end(entry);
        // Invoke the static dispatcher directly with a bare generic name.
        backend
            .compile_static_call(
                "Holder",
                "wrap",
                &[Expr::Literal(crate::ast::Literal::Int(7), Span::unknown())],
            )
            .expect("static generic call should compile");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("wrap__int_a1"),
            "expected the int specialization of wrap, got:\n{}",
            ir
        );
    }

    /// `Regex.fullMatch` must bind to the module wrapper returning a Match,
    /// not to the same-named native that only returns a bool.
    #[test]
    fn static_fullmatch_prefers_compiled_wrapper_over_native() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "regex_wrapper");
        backend.declare_natives();
        let string_ty = native_bridge::titrate_array_type(&context);
        let wrapper = backend.module.add_function(
            "fullMatch",
            context
                .ptr_type(Default::default())
                .fn_type(&[string_ty.into(), string_ty.into()], false),
            None,
        );
        backend
            .functions
            .insert("fullMatch".to_string(), wrapper);
        backend.module_fn_typed.insert(
            (
                "tt.regex.Regex".to_string(),
                "fullMatch".to_string(),
                LlvmBackend::fn_type_key(&[Type::simple("string"), Type::simple("string")]),
            ),
            wrapper,
        );
        let dummy = backend.module.add_function(
            "dummy",
            context.void_type().fn_type(&[], false),
            None,
        );
        backend
            .builder
            .position_at_end(context.append_basic_block(dummy, "entry"));
        let pattern = Expr::Literal(
            crate::ast::Literal::String("a+".to_string()),
            Span::unknown(),
        );
        let text = Expr::Literal(
            crate::ast::Literal::String("aaa".to_string()),
            Span::unknown(),
        );
        backend
            .compile_static_call("Regex", "fullMatch", &[pattern, text])
            .expect("static fullMatch call");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("call ptr @fullMatch"),
            "wrapper call missing: {}",
            ir
        );
        assert!(
            !ir.contains("call void @titrate_native_call_out(ptr @native.name"),
            "native Regex_fullMatch must not be emitted: {}",
            ir
        );
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }
}

#[cfg(test)]
mod math_overload_tests {
    use super::super::LlvmBackend;
    use crate::ast::{Expr, Literal, Span};
    use inkwell::context::Context;
    use inkwell::types::BasicMetadataTypeEnum;

    fn int(n: i64) -> Expr {
        Expr::Literal(Literal::Int(n), Span::unknown())
    }

    fn float(x: f64) -> Expr {
        Expr::Literal(Literal::Float(x), Span::unknown())
    }

    fn backend<'ctx>(context: &'ctx Context) -> LlvmBackend<'ctx> {
        let backend = LlvmBackend::new(context, "math_overload");
        backend.declare_natives();
        let dummy =
            backend
                .module
                .add_function("dummy", context.i32_type().fn_type(&[], false), None);
        backend
            .builder
            .position_at_end(context.append_basic_block(dummy, "entry"));
        backend
    }

    /// Register a module function `module.method` with the given parameter and
    /// return type names, so the qualified-call resolver can select it.
    fn add_overload<'ctx>(
        backend: &mut LlvmBackend<'ctx>,
        context: &'ctx Context,
        module: &str,
        method: &str,
        symbol: &str,
        params: &[&str],
        ret: &str,
    ) {
        let param_tys: Vec<BasicMetadataTypeEnum> = params
            .iter()
            .map(|p| match *p {
                "double" => context.f64_type().into(),
                _ => context.i32_type().into(),
            })
            .collect();
        let fn_ty = match ret {
            "double" => context.f64_type().fn_type(&param_tys, false),
            _ => context.i32_type().fn_type(&param_tys, false),
        };
        let f = backend.module.add_function(symbol, fn_ty, None);
        backend.module_fn_typed.insert(
            (
                module.to_string(),
                method.to_string(),
                params.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
            ),
            f,
        );
    }

    /// Int arguments to `Math.min` widen to the declared `min(double, double)`
    /// overload instead of binding an unrelated bare-name `min`.
    #[test]
    fn math_min_int_args_widen_to_double_overload() {
        let context = Context::create();
        let mut backend = backend(&context);
        add_overload(
            &mut backend,
            &context,
            "Math",
            "min",
            "min_double",
            &["double", "double"],
            "double",
        );
        backend
            .compile_static_call("Math", "min", &[int(2), int(3)])
            .expect("int args must resolve to the double overload");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("call double @min_double("), "{}", ir);
    }

    /// When an int overload exists, exact argument types win over widening.
    #[test]
    fn math_min_exact_int_overload_beats_widening() {
        let context = Context::create();
        let mut backend = backend(&context);
        add_overload(
            &mut backend,
            &context,
            "Math",
            "min",
            "min_double",
            &["double", "double"],
            "double",
        );
        add_overload(
            &mut backend,
            &context,
            "Math",
            "min",
            "min_int",
            &["int", "int"],
            "int",
        );
        backend
            .compile_static_call("Math", "min", &[int(2), int(3)])
            .expect("exact int overload");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("call i32 @min_int("), "{}", ir);
        assert!(!ir.contains("call double @min_double"), "{}", ir);
    }

    /// Double arguments select the double overload without any conversion.
    #[test]
    fn math_min_double_args_pick_double_overload() {
        let context = Context::create();
        let mut backend = backend(&context);
        add_overload(
            &mut backend,
            &context,
            "Math",
            "max",
            "max_double",
            &["double", "double"],
            "double",
        );
        backend
            .compile_static_call("Math", "max", &[float(2.0), float(1.0)])
            .expect("double args");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("call double @max_double("), "{}", ir);
        assert!(!ir.contains("sitofp"), "{}", ir);
    }

    /// `MathAdvanced.sqrt` / `pow` keep dispatching to their native bridge
    /// entry points.
    #[test]
    fn mathadvanced_sqrt_and_pow_dispatch_to_natives() {
        let context = Context::create();
        let mut backend = backend(&context);
        backend
            .compile_static_call("MathAdvanced", "sqrt", &[float(2.0)])
            .expect("sqrt native");
        backend
            .compile_static_call("MathAdvanced", "pow", &[float(2.0), float(3.0)])
            .expect("pow native");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("MathAdvanced_sqrt"), "{}", ir);
        assert!(ir.contains("MathAdvanced_pow"), "{}", ir);
    }

    /// Mixed int/double arguments widen to the double overload: the int is
    /// converted with `sitofp`, not rejected for lacking an exact match.
    #[test]
    fn math_max_mixed_numeric_args_widen_to_double() {
        let context = Context::create();
        let mut backend = backend(&context);
        add_overload(
            &mut backend,
            &context,
            "Math",
            "max",
            "max_double",
            &["double", "double"],
            "double",
        );
        backend
            .compile_static_call("Math", "max", &[int(2), float(3.5)])
            .expect("mixed numeric args must widen to the double overload");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("call double @max_double("), "{}", ir);
        assert!(!ir.contains("call i32 @max_double"), "{}", ir);
    }

    /// A numeric argument passed to a `Variant` parameter on the qualified
    /// overload path is boxed with the numeric marker, matching the user-call
    /// path. Without it the callee would read the value as null.
    #[test]
    fn qualified_overload_boxes_numeric_variant_arg() {
        let context = Context::create();
        let mut backend = backend(&context);
        let i64_ty = context.i64_type();
        let ptr_ty = context.ptr_type(Default::default());
        let variant_ty = context.struct_type(&[i64_ty.into(), ptr_ty.into()], false);
        let fn_ty = context.i32_type().fn_type(&[variant_ty.into()], false);
        let f = backend.module.add_function("take_variant", fn_ty, None);
        backend.module_fn_typed.insert(
            (
                "Math".to_string(),
                "take".to_string(),
                vec!["Variant".to_string()],
            ),
            f,
        );
        backend
            .compile_static_call("Math", "take", &[int(0)])
            .expect("numeric Variant argument must be boxed, not rejected");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("{ i64 0, ptr @.titrate.numeric.box }"),
            "zero must carry the numeric marker:\n{}",
            ir
        );
    }
}
