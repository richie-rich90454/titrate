// Member-access and native-fallback call dispatch

use super::native_bridge;
use super::vtable::{
    build_interface_fat_ptr_type, emit_direct_call, emit_field_access,
    emit_interface_method_call, emit_virtual_call, reshape_container_or_fat_ptr,
};
use super::{IfaceMethodSig, LlvmBackend, LocalVar, StringValue};
use super::types as llvm_types;
use crate::ast::{ClassMember, Expr, Type};
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum};
use inkwell::values::{
    BasicMetadataValueEnum, BasicValue, BasicValueEnum, IntValue, PointerValue, StructValue,
};

impl<'ctx> LlvmBackend<'ctx> {
    /// True when `class_name` declares an instance method named `method`.
    /// Native dispatch must not hijack such calls: e.g. `Regex.match(pattern)`
    /// is a class method taking a string, while the `Regex_match` native takes
    /// (pattern, input) and would receive the Regex struct as its pattern.
    fn class_declares_method(&self, class_name: &str, method: &str) -> bool {
        // Builtin containers have stdlib method declarations but dispatch
        // through native bridge calls, not user class methods.
        if matches!(class_name, "ArrayList" | "HashMap" | "array") {
            return false;
        }
        self.class_decls.get(class_name).is_some_and(|cd| {
            cd.members.iter().any(|m| match m {
                ClassMember::Method(mm) => mm.name == method,
                _ => false,
            })
        })
    }

    /// Resolve a `Class_method` symbol to a function whose LLVM arity matches
    /// the call (`this` + args). Several modules may declare a class with the
    /// same name, so the bare symbol can be an overload of another arity;
    /// prefer an arity-matching mangled overload over that bare symbol.
    fn resolve_method_fn_by_arity(
        &self,
        base: &str,
        argc: usize,
    ) -> Option<inkwell::values::FunctionValue<'ctx>> {
        let arity_ok = |f: &inkwell::values::FunctionValue<'ctx>| {
            f.get_type().get_param_types().len() == argc
        };
        if let Some(f) = self.fn_overloads.get(&(base.to_string(), argc)).copied() {
            if arity_ok(&f) {
                return Some(f);
            }
        }
        if let Some(f) = self.module.get_function(base) {
            if arity_ok(&f) {
                return Some(f);
            }
        }
        self.module.get_functions().find(|f| {
            f.get_name()
                .to_str()
                .ok()
                .is_some_and(|n| n == base || n.starts_with(&format!("{}__", base)))
                && arity_ok(f)
        })
    }

    /// Score how well a declared parameter type matches an argument type for
    /// overload selection. `None` means the pair is clearly incompatible.
    fn overload_param_score(&self, param: &Type, arg: &Type) -> Option<i32> {
        let p = param.name();
        let a = arg.name();
        if p == a {
            return Some(4);
        }
        if p == "Variant" || a == "Variant" || a == "unknown" || p == "unknown" {
            return Some(1);
        }
        // A numeric parameter can never receive a class, string or container.
        if super::types::is_numeric(param) && !super::types::is_numeric(arg) {
            return None;
        }
        if super::types::is_numeric(param) && super::types::is_numeric(arg) {
            return Some(2);
        }
        // Class/interface parameter: accept the arg's class or any ancestor or
        // implemented interface.
        if self.class_infos.contains_key(p) {
            let mut cur = Some(a.to_string());
            while let Some(c) = cur {
                if c == p {
                    return Some(3);
                }
                if let Some(info) = self.class_infos.get(&c) {
                    if info.ifaces.iter().any(|i| i == p) {
                        return Some(3);
                    }
                    cur = info.parent.clone();
                } else {
                    cur = None;
                }
            }
            return None;
        }
        Some(0)
    }

    /// Pick the overload of `class_name.method` whose declared parameter types
    /// best match the argument types. Same-arity overloads share one
    /// `fn_overloads` entry, so arity alone cannot distinguish
    /// `times(double)` from `times(Meter)`.
    fn resolve_method_overload(
        &self,
        class_name: &str,
        method: &str,
        arg_types: &[Type],
    ) -> Option<(inkwell::values::FunctionValue<'ctx>, Vec<Type>)> {
        let decl = self.class_decls.get(class_name)?;
        let base = format!("{}_{}", class_name, method);
        let i8_ptr = self.context.ptr_type(inkwell::AddressSpace::default());
        let mut best: Option<(i32, inkwell::values::FunctionValue<'ctx>, Vec<Type>)> = None;
        for member in &decl.members {
            let ClassMember::Method(m) = member else {
                continue;
            };
            if m.name != method {
                continue;
            }
            let params: Vec<Type> = m
                .params
                .iter()
                .filter(|p| p.name != "self")
                .map(|p| p.typ.clone())
                .collect();
            if params.len() != arg_types.len() {
                continue;
            }
            let arity = params.len() + 1;
            let mut llvm_params: Vec<inkwell::types::BasicMetadataTypeEnum<'ctx>> =
                vec![i8_ptr.into()];
            let mut types_ok = true;
            for p in &params {
                match self.user_param_llvm_type(p) {
                    Ok(t) => llvm_params.push(t.into()),
                    Err(_) => {
                        types_ok = false;
                        break;
                    }
                }
            }
            if !types_ok {
                continue;
            }
            let Ok(ret) = self.sig_ret_llvm_type(m.return_type.as_ref()) else {
                continue;
            };
            let fn_type = match ret {
                Some(r) => r.fn_type(&llvm_params, false),
                None => self.context.void_type().fn_type(&llvm_params, false),
            };
            let llvm_name =
                super::LlvmBackend::overload_symbol(&self.module, &base, arity, fn_type);
            let Some(f) = self.module.get_function(&llvm_name) else {
                continue;
            };
            let mut score = 0i32;
            let mut compatible = true;
            for (p, a) in params.iter().zip(arg_types.iter()) {
                match self.overload_param_score(p, a) {
                    Some(s) => score += s,
                    None => {
                        compatible = false;
                        break;
                    }
                }
            }
            if compatible && best.as_ref().is_none_or(|(bs, _, _)| score > *bs) {
                best = Some((score, f, params));
            }
        }
        best.map(|(_, f, p)| (f, p))
    }

    /// Rebuild an interface fat pointer `{ obj, vtable }` from just the object
    /// pointer. A value read out of a container keeps only the object word, so
    /// the vtable must be recovered by matching the object's class vtable
    /// against every class compiled for this interface.
    fn reconstruct_interface_fat_ptr(
        &mut self,
        obj_ptr: inkwell::values::PointerValue<'ctx>,
        iface_name: &str,
        original_vt: inkwell::values::PointerValue<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let fat_ty = build_interface_fat_ptr_type(self.context);
        let i8_ptr = self.context.ptr_type(Default::default());
        let class_vt = self
            .builder
            .build_load(i8_ptr, obj_ptr, "riface.class.vt")
            .map_err(|e| format!("riface class vtable load failed: {:?}", e))?
            .into_pointer_value();
        let entries: Vec<_> = self
            .interface_vtables
            .iter()
            .filter(|((iface, _), _)| iface == iface_name)
            .filter_map(|((_, class), ivt)| {
                self.class_infos
                    .get(class)
                    .and_then(|ci| ci.vtable_global)
                    .map(|cv| (cv.as_pointer_value(), ivt.as_pointer_value()))
            })
            .collect();
        if entries.is_empty() {
            return super::vtable::emit_interface_fat_ptr(
                self.context,
                &self.builder,
                fat_ty,
                obj_ptr,
                original_vt,
            );
        }
        let parent = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| "riface reconstruction outside a function".to_string())?;
        let merge_bb = self.context.append_basic_block(parent, "riface.merge");
        let mut next_bb = self.context.append_basic_block(parent, "riface.check");
        self.builder
            .build_unconditional_branch(next_bb)
            .map_err(|e| format!("riface entry branch failed: {:?}", e))?;
        let mut incoming: Vec<(BasicValueEnum<'ctx>, inkwell::basic_block::BasicBlock<'ctx>)> =
            Vec::new();
        for (idx, (class_vtable, ivt)) in entries.iter().enumerate() {
            let match_bb = self
                .context
                .append_basic_block(parent, &format!("riface.match{}", idx));
            let skip_bb = self
                .context
                .append_basic_block(parent, &format!("riface.skip{}", idx));
            self.builder.position_at_end(next_bb);
            let expected = class_vtable.const_cast(i8_ptr);
            let same = self
                .builder
                .build_int_compare(inkwell::IntPredicate::EQ, class_vt, expected, "riface.vt.eq")
                .map_err(|e| format!("riface vtable compare failed: {:?}", e))?;
            self.builder
                .build_conditional_branch(same, match_bb, skip_bb)
                .map_err(|e| format!("riface branch failed: {:?}", e))?;
            self.builder.position_at_end(match_bb);
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(|e| format!("riface merge branch failed: {:?}", e))?;
            incoming.push((ivt.const_cast(i8_ptr).into(), match_bb));
            next_bb = skip_bb;
        }
        self.builder.position_at_end(next_bb);
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("riface fallback branch failed: {:?}", e))?;
        incoming.push((original_vt.into(), next_bb));
        self.builder.position_at_end(merge_bb);
        let phi = self
            .builder
            .build_phi(i8_ptr, "riface.vt")
            .map_err(|e| format!("riface phi failed: {:?}", e))?;
        let refs: Vec<_> = incoming
            .iter()
            .map(|(v, b)| (v as &dyn BasicValue, *b))
            .collect();
        phi.add_incoming(&refs);
        super::vtable::emit_interface_fat_ptr(
            self.context,
            &self.builder,
            fat_ty,
            obj_ptr,
            phi.as_basic_value().into_pointer_value(),
        )
    }

    /// Dispatch `method` on a concrete object pointer whose static type is an
    /// interface that does not declare it (e.g. `insert` on a
    /// `BackInsertIterator` held as `Iterator`). The object's class vtable is
    /// matched against every compiled class declaring the method, so the call
    /// reaches the real implementation instead of failing the interface slot
    /// lookup. Returns a typed zero when no candidate matches.
    fn dispatch_extra_interface_method(
        &mut self,
        obj_ptr: inkwell::values::PointerValue<'ctx>,
        method: &str,
        args: &[Expr],
        declared_ret: Option<&Type>,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let candidates: Vec<(String, super::ClassInfo<'ctx>)> = self
            .class_infos
            .iter()
            .filter(|(name, info)| {
                info.vtable_global.is_some()
                    && info.method_names.iter().any(|m| m == method)
                    && self
                        .method_decl_params(name, method)
                        .is_some_and(|p| p.len() == args.len())
            })
            .map(|(n, i)| (n.clone(), i.clone()))
            .collect();
        let declared_ret = declared_ret
            .cloned()
            .or_else(|| candidates.iter().find_map(|(n, _)| self.resolve_method_return(n, method)));
        let phi_ty: BasicTypeEnum<'ctx> = match self.sig_ret_llvm_type(declared_ret.as_ref())? {
            Some(t) => t,
            None => self.context.i32_type().into(),
        };
        if candidates.is_empty() {
            for arg in args {
                self.compile_expr(arg)?;
            }
            return Ok(phi_ty.const_zero());
        }
        let i8_ptr = self.context.ptr_type(Default::default());
        let parent = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| "interface extra method call outside a function".to_string())?;
        let merge_bb = self.context.append_basic_block(parent, "xiface.merge");
        let mut next_bb = self.context.append_basic_block(parent, "xiface.check");
        let vt_gep = self
            .builder
            .build_struct_gep(
                candidates[0].1.struct_type,
                obj_ptr,
                0,
                "xiface.obj.vt.gep",
            )
            .map_err(|e| format!("xiface vtable gep failed: {:?}", e))?;
        let class_vt = self
            .builder
            .build_load(i8_ptr, vt_gep, "xiface.obj.vt")
            .map_err(|e| format!("xiface vtable load failed: {:?}", e))?
            .into_pointer_value();
        self.builder
            .build_unconditional_branch(next_bb)
            .map_err(|e| format!("xiface entry branch failed: {:?}", e))?;
        let mut incoming: Vec<(BasicValueEnum<'ctx>, inkwell::basic_block::BasicBlock<'ctx>)> =
            Vec::new();
        for (idx, (class_name, info)) in candidates.iter().enumerate() {
            let match_bb = self
                .context
                .append_basic_block(parent, &format!("xiface.match{}", idx));
            let skip_bb = self
                .context
                .append_basic_block(parent, &format!("xiface.skip{}", idx));
            self.builder.position_at_end(next_bb);
            let expected = info
                .vtable_global
                .expect("candidate vtable checked above")
                .as_pointer_value()
                .const_cast(i8_ptr);
            let same = self
                .builder
                .build_int_compare(inkwell::IntPredicate::EQ, class_vt, expected, "xiface.vt.eq")
                .map_err(|e| format!("xiface vtable compare failed: {:?}", e))?;
            self.builder
                .build_conditional_branch(same, match_bb, skip_bb)
                .map_err(|e| format!("xiface dispatch branch failed: {:?}", e))?;
            self.builder.position_at_end(match_bb);
            let params = self.method_decl_params(class_name, method);
            let mut arg_vals = Vec::with_capacity(args.len());
            for (i, arg) in args.iter().enumerate() {
                let shaped =
                    self.coerce_user_call_arg(arg, params.as_ref().and_then(|p| p.get(i)), None)?;
                arg_vals.push(Self::meta_to_basic(shaped)?);
            }
            let ret_ty = self
                .resolve_method_return(class_name, method)
                .and_then(|t| self.sig_ret_llvm_type(Some(&t)).ok().flatten());
            let value = emit_virtual_call(
                self.context,
                &self.builder,
                info,
                obj_ptr,
                method,
                &arg_vals,
                ret_ty,
            )?;
            let value = super::vtable::coerce_call_arg(self.context, &self.builder, value, phi_ty)?;
            let pred_bb = self
                .builder
                .get_insert_block()
                .ok_or_else(|| "xiface dispatch lost its insert block".to_string())?;
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(|e| format!("xiface merge branch failed: {:?}", e))?;
            incoming.push((value, pred_bb));
            next_bb = skip_bb;
        }
        self.builder.position_at_end(next_bb);
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("xiface no-match branch failed: {:?}", e))?;
        incoming.push((phi_ty.const_zero(), next_bb));
        self.builder.position_at_end(merge_bb);
        let phi = self
            .builder
            .build_phi(phi_ty, "xiface.result")
            .map_err(|e| format!("xiface phi failed: {:?}", e))?;
        let refs: Vec<_> = incoming
            .iter()
            .map(|(v, b)| (v as &dyn BasicValue, *b))
            .collect();
        phi.add_incoming(&refs);
        Ok(phi.as_basic_value())
    }

    /// Dispatch a method call on a generic-class receiver by the object's
    /// runtime vtable.
    ///
    /// A generic factory whose type argument is unbound builds `Future<Variant>`
    /// (the VM's dynamic default), yet the local holding it is declared
    /// `Future<int>`. Calling the statically resolved specialization then reads
    /// fields at the wrong offsets. Every specialization of the same generic
    /// base shares the vtable-pointer-first layout, so match the object's
    /// vtable against each compiled specialization and call the one that
    /// actually built the object. Returns `None` when there is nothing to
    /// disambiguate (a single specialization, or an incompatible ABI), leaving
    /// the ordinary static dispatch untouched.
    fn try_dispatch_generic_runtime(
        &mut self,
        obj_ptr: PointerValue<'ctx>,
        class_name: &str,
        method: &str,
        args: &[Expr],
        explicit_type_args: &[Type],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        if !explicit_type_args.is_empty() {
            return Ok(None);
        }
        let leaf = class_name.rsplit(['.', ':']).next().unwrap_or(class_name);
        let Some((base, _)) = leaf.split_once("__") else {
            return Ok(None);
        };
        let Some((template_key, template_decl)) = self.find_generic_class_decl(base) else {
            return Ok(None);
        };
        // The unbound-factory default is always the Variant specialization, so
        // make sure it exists even if it was not compiled yet (the callee may be
        // emitted before its caller). Best effort: a failed instantiation leaves
        // the existing dispatch path in place.
        if leaf != format!("{}__Variant", base) {
            let erased = vec![Type::simple("Variant"); template_decl.type_params.len()];
            let _ = self.resolve_mono_class(&Type::generic(&template_key, erased));
        }
        let prefix = format!("{}__", base);
        let Some(static_fn) =
            self.resolve_method_fn_by_arity(&format!("{}_{}", class_name, method), args.len() + 1)
        else {
            return Ok(None);
        };
        // A method whose signature still names a type parameter needs the
        // existing call-site specialization path; a vtable switch would skip it.
        if !self
            .unresolved_method_type_params(class_name, method)
            .is_empty()
        {
            return Ok(None);
        }
        let static_params = static_fn.get_type().get_param_types();
        let static_ret = static_fn.get_type().get_return_type();
        let phi_ty: BasicTypeEnum<'ctx> =
            static_ret.unwrap_or_else(|| self.context.i32_type().into());
        let i32_ty: BasicTypeEnum<'ctx> = self.context.i32_type().into();
        let i8_ptr = self.context.ptr_type(Default::default());

        // Gather specializations of the same generic base that declare the
        // method with an identical native parameter ABI and a coercible return.
        let infos: Vec<(String, super::ClassInfo<'ctx>)> = self
            .class_infos
            .iter()
            .map(|(n, i)| (n.clone(), i.clone()))
            .collect();
        let mut candidates: Vec<(
            String,
            super::ClassInfo<'ctx>,
            inkwell::values::FunctionValue<'ctx>,
        )> = Vec::new();
        for (name, info) in infos {
            let l = name.rsplit(['.', ':']).next().unwrap_or(&name);
            if !(l == base || l.starts_with(&prefix)) {
                continue;
            }
            if info.vtable_global.is_none() || !info.method_names.iter().any(|m| m == method) {
                continue;
            }
            if !self.unresolved_method_type_params(&name, method).is_empty() {
                return Ok(None);
            }
            let Some(f) =
                self.resolve_method_fn_by_arity(&format!("{}_{}", name, method), args.len() + 1)
            else {
                continue;
            };
            let params = f.get_type().get_param_types();
            if params.len() != static_params.len()
                || params.iter().zip(static_params.iter()).any(|(a, b)| a != b)
            {
                continue;
            }
            let coercible = match f.get_type().get_return_type() {
                None => phi_ty == i32_ty,
                Some(r) => {
                    r == phi_ty
                        || (r.is_int_type() && phi_ty.is_int_type())
                        || (r.is_float_type() && phi_ty.is_float_type())
                        || (r.is_int_type() && phi_ty.is_float_type())
                        || (r.is_float_type() && phi_ty.is_int_type())
                        || (r.is_struct_type()
                            && phi_ty.is_int_type()
                            && r.into_struct_type().count_fields() == 2)
                }
            };
            if !coercible {
                return Ok(None);
            }
            candidates.push((name, info, f));
        }
        if candidates.len() < 2 || !candidates.iter().any(|(n, _, _)| n != class_name) {
            return Ok(None);
        }
        candidates.sort_by(|a, b| a.0.cmp(&b.0));
        let Some(static_info) = self.class_infos.get(class_name).cloned() else {
            return Ok(None);
        };
        let parent = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| "generic dispatch outside a function".to_string())?;
        let merge_bb = self.context.append_basic_block(parent, "gdispatch.merge");
        let first_check = self.context.append_basic_block(parent, "gdispatch.check");
        self.builder
            .build_unconditional_branch(first_check)
            .map_err(|e| format!("gdispatch entry branch failed: {:?}", e))?;
        self.builder.position_at_end(first_check);
        let vt_gep = self
            .builder
            .build_struct_gep(static_info.struct_type, obj_ptr, 0, "gdispatch.vt.gep")
            .map_err(|e| format!("gdispatch vtable gep failed: {:?}", e))?;
        let vtable = self
            .builder
            .build_load(i8_ptr, vt_gep, "gdispatch.vt")
            .map_err(|e| format!("gdispatch vtable load failed: {:?}", e))?
            .into_pointer_value();

        let mut incoming: Vec<(BasicValueEnum<'ctx>, inkwell::basic_block::BasicBlock<'ctx>)> =
            Vec::new();
        let mut next_bb = first_check;
        for (idx, (name, info, f)) in candidates.iter().enumerate() {
            let match_bb = self
                .context
                .append_basic_block(parent, &format!("gdispatch.match{}", idx));
            let skip_bb = self
                .context
                .append_basic_block(parent, &format!("gdispatch.skip{}", idx));
            self.builder.position_at_end(next_bb);
            let expected = info
                .vtable_global
                .expect("candidate vtable checked above")
                .as_pointer_value()
                .const_cast(i8_ptr);
            let same = self
                .builder
                .build_int_compare(inkwell::IntPredicate::EQ, vtable, expected, "gdispatch.eq")
                .map_err(|e| format!("gdispatch vtable compare failed: {:?}", e))?;
            self.builder
                .build_conditional_branch(same, match_bb, skip_bb)
                .map_err(|e| format!("gdispatch branch failed: {:?}", e))?;
            self.builder.position_at_end(match_bb);
            // Shape args against this candidate's declaration: a Variant
            // parameter must receive a self-describing payload (object pointer
            // or numeric marker), which the plain LLVM-signature path cannot
            // build for a class instance.
            let callee_params = self.method_decl_params(&name, method);
            let llvm_params = f.get_type().get_param_types();
            let mut arg_vals: Vec<BasicValueEnum> = Vec::with_capacity(args.len());
            for (ai, arg) in args.iter().enumerate() {
                let pty = callee_params.as_ref().and_then(|p| p.get(ai));
                let pllvm = llvm_params
                    .get(ai + 1)
                    .copied()
                    .and_then(super::vtable::basic_metadata_to_basic_type);
                let v = if pty.is_some() {
                    Self::meta_to_basic(self.shape_variant_arg(arg, pty, pllvm)?)?
                } else if pllvm.is_some_and(|t| t.is_pointer_type())
                    && Self::is_shared_container_ty(&self.infer_expr_type(arg))
                {
                    self.container_slot_ptr(arg)?.into()
                } else {
                    self.compile_expr(arg)?
                };
                arg_vals.push(v);
            }
            let value = emit_direct_call(self.context, &self.builder, *f, obj_ptr, &arg_vals)?;
            let value = if f.get_type().get_return_type().is_none() {
                phi_ty.const_zero()
            } else {
                self.cast_value_to_type(value, phi_ty)?
            };
            let pred_bb = self
                .builder
                .get_insert_block()
                .ok_or_else(|| format!("gdispatch lost the block for '{}'", name))?;
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(|e| format!("gdispatch merge branch failed: {:?}", e))?;
            incoming.push((value, pred_bb));
            next_bb = skip_bb;
        }

        // No vtable matched: keep the old static behavior (a virtual call
        // through the object's vtable with the statically declared signature).
        self.builder.position_at_end(next_bb);
        // Shape the fallback like the candidates: a Variant parameter needs the
        // self-describing payload, which the bare LLVM signature cannot build
        // for a class instance. Other parameters keep their exact coercion.
        let fallback_params = self.method_decl_params(class_name, method);
        let fallback_args =
            self.build_method_call_args(static_fn, fallback_params.as_deref(), args)?;
        let fallback = emit_virtual_call(
            self.context,
            &self.builder,
            &static_info,
            obj_ptr,
            method,
            &fallback_args,
            static_ret,
        )?;
        let fallback = if static_ret.is_none() {
            phi_ty.const_zero()
        } else {
            self.cast_value_to_type(fallback, phi_ty)?
        };
        let pred_bb = self
            .builder
            .get_insert_block()
            .ok_or_else(|| "gdispatch fallback lost its block".to_string())?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("gdispatch fallback branch failed: {:?}", e))?;
        incoming.push((fallback, pred_bb));

        self.builder.position_at_end(merge_bb);
        let phi = self
            .builder
            .build_phi(phi_ty, "gdispatch.result")
            .map_err(|e| format!("gdispatch phi failed: {:?}", e))?;
        let refs: Vec<_> = incoming
            .iter()
            .map(|(v, b)| (v as &dyn BasicValue, *b))
            .collect();
        phi.add_incoming(&refs);
        Ok(Some(phi.as_basic_value()))
    }

    /// True when `class_name` or any ancestor declares an instance method
    /// named `method`. A fn-valued field must not shadow ordinary dispatch.
    fn class_chain_declares_method(&self, class_name: &str, method: &str) -> bool {
        let mut current = Some(class_name.to_string());
        let mut visited = std::collections::HashSet::new();
        while let Some(name) = current {
            if !visited.insert(name.clone()) {
                break;
            }
            let has_method = self
                .class_infos
                .get(&name)
                .is_some_and(|ci| ci.method_names.iter().any(|m| m == method))
                || self.class_decls.get(&name).is_some_and(|cd| {
                    cd.members
                        .iter()
                        .any(|m| matches!(m, ClassMember::Method(mm) if mm.name == method))
                });
            if has_method {
                return true;
            }
            current = self
                .class_infos
                .get(&name)
                .and_then(|ci| ci.parent.clone())
                .or_else(|| {
                    self.class_decls
                        .get(&name)
                        .and_then(|cd| cd.parent.as_ref().map(|t| t.name().to_string()))
                });
        }
        false
    }

    /// Sentinel carried in an integer slot to mean "null" (a missing key):
    /// the signed minimum of the slot's own width (i32::MIN for int,
    /// i64::MIN for long), matching the `null.cmp` sentinel in binary.rs so
    /// `map.get(missing) == null` holds for every integer width. `toString`
    /// renders it as "null" just like the VM does.
    fn null_int_sentinel(ty: inkwell::types::IntType<'ctx>) -> inkwell::values::IntValue<'ctx> {
        let width = ty.get_bit_width();
        if width <= 1 {
            return ty.const_zero();
        }
        let raw = (i64::MIN >> (64 - width)) as u64;
        let masked = if width >= 64 { raw } else { raw & ((1u64 << width) - 1) };
        ty.const_int(masked, false)
    }

    /// Handle ids are namespaced by the native runtime at 2^62
    /// (titrate_native's HANDLE_ID_BASE), so they never collide with real
    /// lengths or compiled object pointers.
    const HANDLE_ID_BASE: i64 = 1 << 62;

    /// Build a `TitrateValue` tagged `TV_CLASS_INSTANCE` around a runtime handle
    /// id, so the native runtime resolves it to the registered class instance
    /// instead of codegen dereferencing the id as an object pointer.
    fn build_handle_titrate_value(
        &mut self,
        id: inkwell::values::IntValue<'ctx>,
        type_tag: inkwell::values::IntValue<'ctx>,
    ) -> Result<inkwell::values::StructValue<'ctx>, String> {
        let tv_ty = native_bridge::titrate_value_type(self.context);
        let payload_ty = self.context.i8_type().array_type(16);
        let ptr_ty = self.context.ptr_type(inkwell::AddressSpace::default());
        let payload_alloca = self.build_entry_alloca(payload_ty.into(), "variant.handle.payload")?;
        self.builder
            .build_store(payload_alloca, payload_ty.const_zero())
            .map_err(|e| format!("variant handle payload zero failed: {:?}", e))?;
        let i64_ty = self.context.i64_type();
        let id_ptr = self
            .builder
            .build_bit_cast(payload_alloca, ptr_ty, "variant.handle.idptr")
            .map_err(|e| format!("variant handle idptr failed: {:?}", e))?
            .into_pointer_value();
        self.builder
            .build_store(id_ptr, id)
            .map_err(|e| format!("variant handle id store failed: {:?}", e))?;
        let tag_ptr = unsafe {
            self.builder.build_gep(
                i64_ty,
                id_ptr,
                &[i64_ty.const_int(1, false)],
                "variant.handle.tagptr",
            )
        }
        .map_err(|e| format!("variant handle tag gep failed: {:?}", e))?;
        let type_tag = self
            .builder
            .build_int_truncate(type_tag, self.context.i32_type(), "variant.handle.type_tag")
            .map_err(|e| format!("variant handle type tag truncate failed: {:?}", e))?;
        self.builder
            .build_store(tag_ptr, type_tag)
            .map_err(|e| format!("variant handle type tag store failed: {:?}", e))?;
        let payload = self
            .builder
            .build_load(payload_ty, payload_alloca, "variant.handle.payload.val")
            .map_err(|e| format!("variant handle payload load failed: {:?}", e))?;
        let i32_ty = self.context.i32_type();
        let tv = self
            .builder
            .build_insert_value(
                tv_ty.const_zero(),
                i32_ty.const_int(native_bridge::TV_CLASS_INSTANCE as u64, false),
                0,
                "variant.handle.tag",
            )
            .and_then(|v| self.builder.build_insert_value(v, i32_ty.const_zero(), 1, "variant.handle.pad"))
            .and_then(|v| self.builder.build_insert_value(v, payload, 2, "variant.handle.payload.field"))
            .map_err(|e| format!("variant handle TitrateValue failed: {:?}", e))?;
        match tv {
            inkwell::values::AggregateValueEnum::StructValue(sv) => Ok(sv),
            _ => Err("variant handle TitrateValue was not a struct".to_string()),
        }
    }

    /// Shape-word convention for a numeric `Variant` slot: word 1 holds the
    /// numeric marker for int/long, or the small float width code the runtime
    /// decodes (1 = half, 2 = float, 3 = double, 4 = quad). Returns
    /// `(is_numeric, shape word bits)`.
    pub(super) fn numeric_shape_for_tag(
        &self,
        tag: IntValue<'ctx>,
    ) -> Result<(IntValue<'ctx>, IntValue<'ctx>), String> {
        let i32_ty = self.context.i32_type();
        let i64_ty = self.context.i64_type();
        let eq = |t: i32, name: &str| -> Result<IntValue<'ctx>, String> {
            self.builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    tag,
                    i32_ty.const_int(t as u64, false),
                    name,
                )
                .map_err(|e| format!("{} failed: {:?}", name, e))
        };
        let is_int = eq(native_bridge::TV_INT, "numshape.int")?;
        let is_long = eq(native_bridge::TV_LONG, "numshape.long")?;
        let is_half = eq(native_bridge::TV_HALF, "numshape.half")?;
        let is_float = eq(native_bridge::TV_FLOAT, "numshape.float")?;
        let is_double = eq(native_bridge::TV_DOUBLE, "numshape.double")?;
        let is_quad = eq(native_bridge::TV_QUAD, "numshape.quad")?;
        let is_bool = eq(native_bridge::TV_BOOL, "numshape.bool")?;
        let or = |a, b, name| {
            self.builder
                .build_or(a, b, name)
                .map_err(|e| format!("{} failed: {:?}", name, e))
        };
        let int_like = or(is_int, is_long, "numshape.intlike")?;
        let float_like = or(is_half, is_float, "numshape.floatlike")?;
        let float_like = or(float_like, is_double, "numshape.floatlike")?;
        let float_like = or(float_like, is_quad, "numshape.floatlike")?;
        let is_numeric = or(int_like, float_like, "numshape.numeric")?;
        let marker = self
            .builder
            .build_ptr_to_int(self.numeric_box_marker(), i64_ty, "numshape.marker")
            .map_err(|e| format!("numshape marker bits failed: {:?}", e))?;
        let mut shape = i64_ty.const_zero();
        for (cond, code, name) in [
            (is_half, 1u64, "numshape.half.code"),
            (is_float, 2, "numshape.float.code"),
            (is_double, 3, "numshape.double.code"),
            (is_quad, 4, "numshape.quad.code"),
        ] {
            shape = self
                .builder
                .build_select(cond, i64_ty.const_int(code, false), shape, name)
                .map_err(|e| format!("{} failed: {:?}", name, e))?
                .into_int_value();
        }
        shape = self
            .builder
            .build_select(int_like, marker, shape, "numshape.int.code")
            .map_err(|e| format!("numshape int code failed: {:?}", e))?
            .into_int_value();
        shape = self
            .builder
            .build_select(
                is_bool,
                i64_ty.const_int(super::assign::VARIANT_BOOL_CODE, false),
                shape,
                "numshape.bool.code",
            )
            .map_err(|e| format!("numshape bool code failed: {:?}", e))?
            .into_int_value();
        Ok((is_numeric, shape))
    }

    /// Split a `Variant` slot's shape word into `(is_marker, width_code)`:
    /// `is_marker` is the numeric int/long marker pointer and `width_code` is
    /// 1..=4 for a boxed half/float/double/quad, 5 for a bool, 0 otherwise. A
    /// null shape is not numeric here; callers treat `{ payload, null }` as a
    /// legacy number.
    pub(super) fn variant_shape_words(
        &self,
        shape: PointerValue<'ctx>,
    ) -> Result<(IntValue<'ctx>, IntValue<'ctx>), String> {
        let i64_ty = self.context.i64_type();
        let bits = self
            .builder
            .build_ptr_to_int(shape, i64_ty, "variant.shape.bits")
            .map_err(|e| format!("variant shape bits failed: {:?}", e))?;
        let marker = self
            .builder
            .build_ptr_to_int(self.numeric_box_marker(), i64_ty, "variant.shape.marker")
            .map_err(|e| format!("variant shape marker failed: {:?}", e))?;
        let is_marker = self
            .builder
            .build_int_compare(inkwell::IntPredicate::EQ, bits, marker, "variant.shape.ismarker")
            .map_err(|e| format!("variant shape marker compare failed: {:?}", e))?;
        let mut code = i64_ty.const_zero();
        for (n, name) in [(1u64, "half"), (2, "float"), (3, "double"), (4, "quad"), (5, "bool")] {
            let eq = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    bits,
                    i64_ty.const_int(n, false),
                    &format!("variant.shape.{}", name),
                )
                .map_err(|e| format!("variant shape {} compare failed: {:?}", name, e))?;
            code = self
                .builder
                .build_select(eq, i64_ty.const_int(n, false), code, &format!("variant.shape.{}.code", name))
                .map_err(|e| format!("variant shape {} select failed: {:?}", name, e))?
                .into_int_value();
        }
        Ok((is_marker, code))
    }

    /// Call `HashMap_get` and reinterpret its raw payload as the map's declared
    /// value type. Reads the raw `TitrateValue` so a missing key (TV_NULL /
    /// TV_VOID) can be distinguished from a stored zero.
    fn compile_hashmap_get_typed(
        &mut self,
        obj: &Expr,
        key: &Expr,
        value_ty: &Type,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let obj_val = self.compile_expr(obj)?;
        let key_val = self.compile_expr(key)?;
        let obj_ty = self.infer_expr_type(obj);
        let key_ty = self.infer_expr_type(key);
        let tv = self.compile_native_call_raw(
            "HashMap_get",
            &[obj_val, key_val],
            &[obj_ty, key_ty],
        )?;
        let tag = self
            .builder
            .build_extract_value(tv, 0, "map.get.tag")
            .map_err(|e| format!("map get tag extract failed: {:?}", e))?
            .into_int_value();
        let i32_ty = self.context.i32_type();
        let is_null = self
            .builder
            .build_int_compare(
                inkwell::IntPredicate::ULE,
                tag,
                i32_ty.const_int(native_bridge::TV_NULL as u64, false),
                "map.get.isnull",
            )
            .map_err(|e| format!("map get null cmp failed: {:?}", e))?;
        let payload = self
            .builder
            .build_extract_value(tv, 2, "map.get.payload")
            .map_err(|e| format!("map get payload extract failed: {:?}", e))?
            .into_array_value();
        let payload_ty = self.context.i8_type().array_type(16);
        let slot = self
            .builder
            .build_alloca(payload_ty, "map.get.payload.slot")
            .map_err(|e| format!("map get payload alloca failed: {:?}", e))?;
        self.builder
            .build_store(slot, payload)
            .map_err(|e| format!("map get payload store failed: {:?}", e))?;
        let val_ptr = self
            .builder
            .build_bit_cast(slot, self.context.ptr_type(Default::default()), "map.get.valptr")
            .map_err(|e| format!("map get payload bitcast failed: {:?}", e))?
            .into_pointer_value();
        // A `Variant` value may be a boxed scalar (marshalled as TV_STRING
        // with `{value, marker}` payload) or a real class instance (raw
        // pointer in the first word). Rebuild the struct for the former;
        // reading its first word as a pointer produced address 5 for `5`.
        if value_ty.name() == "Variant" {
            let struct_ty = self.container_type();
            let struct_basic: inkwell::types::BasicTypeEnum = struct_ty.into();
            let raw = self
                .builder
                .build_load(struct_basic, val_ptr, "map.get.variant")
                .map_err(|e| format!("map get variant load failed: {:?}", e))?;
            let obj_bits = self
                .builder
                .build_load(self.context.i64_type(), val_ptr, "map.get.variant.obj.bits")
                .map_err(|e| format!("map get variant obj load failed: {:?}", e))?
                .into_int_value();
            let obj_ptr = self
                .builder
                .build_int_to_ptr(
                    obj_bits,
                    self.context.ptr_type(Default::default()),
                    "map.get.variant.obj",
                )
                .map_err(|e| format!("map get variant int_to_ptr failed: {:?}", e))?;
            let instance = self
                .builder
                .build_insert_value(
                    struct_ty.const_zero(),
                    obj_ptr,
                    1,
                    "map.get.variant.instance",
                )
                .map_err(|e| format!("map get variant insert failed: {:?}", e))?
                .into_struct_value()
                .into();
            let boxed_tags = [
                native_bridge::TV_STRING,
                // A container payload is `{ len, data }`, not an instance
                // pointer; reading it through the instance path yielded len 0.
                native_bridge::TV_ARRAY,
                native_bridge::TV_BOOL,
                native_bridge::TV_INT,
                native_bridge::TV_LONG,
                native_bridge::TV_FLOAT,
                native_bridge::TV_DOUBLE,
                native_bridge::TV_HALF,
                native_bridge::TV_QUAD,
            ];
            let mut is_boxed = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    tag,
                    i32_ty.const_int(boxed_tags[0] as u64, false),
                    "map.get.variant.boxed",
                )
                .map_err(|e| format!("map get variant boxed cmp failed: {:?}", e))?;
            for t in boxed_tags.iter().skip(1) {
                let eq = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        tag,
                        i32_ty.const_int(*t as u64, false),
                        "map.get.variant.boxed.more",
                    )
                    .map_err(|e| format!("map get variant boxed cmp failed: {:?}", e))?;
                is_boxed = self
                    .builder
                    .build_or(is_boxed, eq, "map.get.variant.boxed.or")
                    .map_err(|e| format!("map get variant boxed or failed: {:?}", e))?;
            }
            let selected = self
                .builder
                .build_select(is_boxed, raw, instance, "map.get.value")
                .map_err(|e| format!("map get variant select failed: {:?}", e))?;
            // A numeric payload keeps its identity in the shape word so later
            // marshalling, `is` and toString treat it as a number, not as a
            // {length, data} string (10 == 10 compared 10 bytes of null). A
            // bool uses its own shape code so it survives as bool, not int.
            let (is_numeric, shape_bits) = self.numeric_shape_for_tag(tag)?;
            let is_bool = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    tag,
                    i32_ty.const_int(native_bridge::TV_BOOL as u64, false),
                    "map.get.variant.isbool",
                )
                .map_err(|e| format!("map get variant is-bool cmp failed: {:?}", e))?;
            let has_shape = self
                .builder
                .build_or(is_numeric, is_bool, "map.get.variant.hasshape")
                .map_err(|e| format!("map get variant has-shape or failed: {:?}", e))?;
            let shape = self
                .builder
                .build_int_to_ptr(
                    shape_bits,
                    self.context.ptr_type(Default::default()),
                    "map.get.variant.shape",
                )
                .map_err(|e| format!("map get variant shape int_to_ptr failed: {:?}", e))?;
            let marked = self
                .builder
                .build_insert_value(
                    raw.into_struct_value(),
                    shape,
                    1,
                    "map.get.variant.marked",
                )
                .map_err(|e| format!("map get variant marker insert failed: {:?}", e))?
                .into_struct_value();
            return self
                .builder
                .build_select(has_shape, marked, selected.into_struct_value(), "map.get.variant.tagged")
                .map_err(|e| format!("map get variant tagged select failed: {:?}", e));
        }
        // Class instances (e.g. JsonValue) are stored in the container as a
        // raw pointer in the payload. Read it back as a pointer, not an int,
        // otherwise `get` yields a truncated bogus address.
        if self.class_infos.contains_key(value_ty.name()) {
            let bits = self
                .builder
                .build_load(self.context.i64_type(), val_ptr, "map.get.ptr.bits")
                .map_err(|e| format!("map get ptr load failed: {:?}", e))?
                .into_int_value();
            let ptr_ty = self.context.ptr_type(Default::default());
            let ptr = self
                .builder
                .build_int_to_ptr(bits, ptr_ty, "map.get.ptr")
                .map_err(|e| format!("map get int_to_ptr failed: {:?}", e))?;
            return self
                .builder
                .build_select(is_null, ptr_ty.const_null(), ptr, "map.get.value")
                .map_err(|e| format!("map get ptr select failed: {:?}", e));
        }
        let raw = match value_ty.name() {
            // A missing key must not read back as 0.0: select a canonical NaN
            // so it propagates through arithmetic instead of looking like a
            // real zero value.
            // shortcut: `get(missing) == null` on a float still needs float-vs-
            // null comparison in binary.rs; upgrade when that lands.
            "double" | "float" | "half" | "quad" => {
                let d = self
                    .builder
                    .build_load(self.context.f64_type(), val_ptr, "map.get.double")
                    .map_err(|e| format!("map get double load failed: {:?}", e))?
                    .into_float_value();
                let nan = self.context.f64_type().const_float(f64::NAN);
                return self
                    .builder
                    .build_select(is_null, nan, d, "map.get.double.value")
                    .map_err(|e| format!("map get double select failed: {:?}", e));
            }
            "string" => {
                let str_ty = llvm_types::string_type(self.context).into_struct_type();
                let sv = self
                    .builder
                    .build_load(str_ty, val_ptr, "map.get.string")
                    .map_err(|e| format!("map get string load failed: {:?}", e))?
                    .into_struct_value();
                let len = self
                    .builder
                    .build_extract_value(sv, 0, "map.get.string.len")
                    .map_err(|e| format!("map get string len failed: {:?}", e))?
                    .into_int_value();
                let ptr = self
                    .builder
                    .build_extract_value(sv, 1, "map.get.string.ptr")
                    .map_err(|e| format!("map get string ptr failed: {:?}", e))?
                    .into_pointer_value();
                let aware = self.null_aware_string(StringValue { len, ptr })?;
                let out = self
                    .builder
                    .build_insert_value(str_ty.const_zero(), aware.len, 0, "map.get.string.out.len")
                    .and_then(|v| {
                        self.builder
                            .build_insert_value(v, aware.ptr, 1, "map.get.string.out.ptr")
                    })
                    .map_err(|e| format!("map get string out failed: {:?}", e))?;
                return match out {
                    inkwell::values::AggregateValueEnum::StructValue(sv) => Ok(sv.into()),
                    _ => Err("map get string result was not a struct".to_string()),
                };
            }
            "long" | "u64" | "size" => self
                .builder
                .build_load(self.context.i64_type(), val_ptr, "map.get.long")
                .map_err(|e| format!("map get long load failed: {:?}", e))?
                .into_int_value(),
            _ => self
                .builder
                .build_load(i32_ty, val_ptr, "map.get.int")
                .map_err(|e| format!("map get int load failed: {:?}", e))?
                .into_int_value(),
        };
        // The missing-key sentinel must have the same LLVM width as the map's
        // declared value type; an i32 sentinel for a long (i64) value trips
        // LLVM's select-operand assertion.
        let sentinel = Self::null_int_sentinel(raw.get_type());
        let result = self
            .builder
            .build_select(is_null, sentinel, raw, "map.get.value")
            .map_err(|e| format!("map get select failed: {:?}", e))?;
        if value_ty.name() == "bool" {
            return self
                .builder
                .build_int_truncate(result.into_int_value(), self.context.bool_type(), "map.get.bool")
                .map(|v| v.into())
                .map_err(|e| format!("map get bool trunc failed: {:?}", e));
        }
        Ok(result)
    }

    /// Lower the HashMap stdlib wrapper methods that have no native shim by
    /// composing the existing field-level natives. The stdlib `HashMap` class
    /// is represented natively as the builtin map value, so its methods must
    /// be reproduced here instead of dispatching through the class vtable.
    fn compile_hashmap_wrapper_method(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let map_ty = self.infer_expr_type(obj);
        let key_ty = self.infer_expr_type(&args[0]);
        let value_ty = map_ty
            .params()
            .get(1)
            .cloned()
            .unwrap_or_else(|| Type::simple("Variant"));

        let map_val = self.compile_expr(obj)?;
        let key_val = self.compile_expr(&args[0])?;
        let has = self
            .compile_native_call_declared(
                "HashMap_containsKey",
                &[map_val, key_val],
                &[map_ty.clone(), key_ty.clone()],
                None,
            )?
            .into_int_value();

        let old = self.compile_hashmap_get_typed(obj, &args[0], &value_ty)?;
        let old_ty = old.get_type();

        match method {
            "getOrDefault" => {
                let default = self.compile_expr(&args[1])?;
                let default = self.cast_value_to_type(default, old_ty)?;
                self.builder
                    .build_select(has, old, default, "map.getordefault")
                    .map_err(|e| format!("map getOrDefault select failed: {:?}", e))
            }
            "putIfAbsent" => {
                let val = self.compile_expr(&args[1])?;
                let val = self.cast_value_to_type(val, old_ty)?;
                let put = self.compile_native_call_declared(
                    "HashMap_put",
                    &[map_val, key_val, val],
                    &[map_ty.clone(), key_ty.clone(), value_ty.clone()],
                    Some(&map_ty),
                )?;
                let final_map = self
                    .builder
                    .build_select(has, map_val, put, "map.putifabsent")
                    .map_err(|e| format!("map putIfAbsent select failed: {:?}", e))?;
                self.store_back_member_container(obj, final_map)?;
                self.builder
                    .build_select(has, old, val, "map.putifabsent.ret")
                    .map_err(|e| format!("map putIfAbsent ret select failed: {:?}", e))
            }
            "replace" => {
                let val = self.compile_expr(&args[1])?;
                let val = self.cast_value_to_type(val, old_ty)?;
                let put = self.compile_native_call_declared(
                    "HashMap_put",
                    &[map_val, key_val, val],
                    &[map_ty.clone(), key_ty.clone(), value_ty.clone()],
                    Some(&map_ty),
                )?;
                let final_map = self
                    .builder
                    .build_select(has, put, map_val, "map.replace")
                    .map_err(|e| format!("map replace select failed: {:?}", e))?;
                self.store_back_member_container(obj, final_map)?;
                Ok(old)
            }
            "pop" => {
                let removed = self.compile_native_call_declared(
                    "HashMap_remove",
                    &[map_val, key_val],
                    &[map_ty.clone(), key_ty.clone()],
                    Some(&map_ty),
                )?;
                let final_map = self
                    .builder
                    .build_select(has, removed, map_val, "map.pop")
                    .map_err(|e| format!("map pop select failed: {:?}", e))?;
                self.store_back_member_container(obj, final_map)?;
                if args.len() >= 2 {
                    let default = self.compile_expr(&args[1])?;
                    let default = self.cast_value_to_type(default, old_ty)?;
                    self.builder
                        .build_select(has, old, default, "map.pop.ret")
                        .map_err(|e| format!("map pop ret select failed: {:?}", e))
                } else {
                    Ok(old)
                }
            }
            "computeIfAbsent" => {
                // shortcut: the mapper runs even when the key is present, because
                // the value-copy bridge has no lazy branch here; upgrade if a
                // mapper with observable side effects is passed.
                let mapped = self.invoke_closure_expr(
                    &args[1],
                    vec![args[0].clone()],
                    &value_ty,
                )?;
                let mapped = self.cast_value_to_type(mapped, old_ty)?;
                let put = self.compile_native_call_declared(
                    "HashMap_put",
                    &[map_val, key_val, mapped],
                    &[map_ty.clone(), key_ty.clone(), value_ty.clone()],
                    Some(&map_ty),
                )?;
                let final_map = self
                    .builder
                    .build_select(has, map_val, put, "map.computeifabsent")
                    .map_err(|e| format!("map computeIfAbsent select failed: {:?}", e))?;
                self.store_back_member_container(obj, final_map)?;
                self.builder
                    .build_select(has, old, mapped, "map.computeifabsent.ret")
                    .map_err(|e| format!("map computeIfAbsent ret select failed: {:?}", e))
            }
            "merge" => {
                // shortcut: the remapper runs even for an absent key (old is
                // null then); upgrade if a remapper with observable side
                // effects is passed.
                let val = self.compile_expr(&args[1])?;
                let val = self.cast_value_to_type(val, old_ty)?;
                // Bind the old value to a temporary local so the remapper can
                // be invoked with `(old, new)` expressions.
                let tmp = format!("__wrap_old_{}", self.string_counter);
                self.string_counter += 1;
                let slot = self
                    .builder
                    .build_alloca(old_ty, "wrap.old.slot")
                    .map_err(|e| format!("wrap old alloca failed: {:?}", e))?;
                self.builder
                    .build_store(slot, old)
                    .map_err(|e| format!("wrap old store failed: {:?}", e))?;
                self.locals.insert(
                    tmp.clone(),
                    super::LocalVar {
                        ptr: slot,
                        ty: old_ty,
                        titrate_type: Some(value_ty.name().to_string()),
                        full_type: Some(value_ty.clone()),
                        shared: false,
                        closure_sig: None,
                    },
                );
                let merged = self.invoke_closure_expr(
                    &args[2],
                    vec![
                        Expr::Identifier(tmp.clone(), crate::ast::Span::unknown()),
                        args[1].clone(),
                    ],
                    &value_ty,
                )?;
                self.locals.remove(&tmp);
                let merged = self.cast_value_to_type(merged, old_ty)?;
                let put_merged = self.compile_native_call_declared(
                    "HashMap_put",
                    &[map_val, key_val, merged],
                    &[map_ty.clone(), key_ty.clone(), value_ty.clone()],
                    Some(&map_ty),
                )?;
                let put_val = self.compile_native_call_declared(
                    "HashMap_put",
                    &[map_val, key_val, val],
                    &[map_ty.clone(), key_ty.clone(), value_ty.clone()],
                    Some(&map_ty),
                )?;
                let final_map = self
                    .builder
                    .build_select(has, put_merged, put_val, "map.merge")
                    .map_err(|e| format!("map merge select failed: {:?}", e))?;
                self.store_back_member_container(obj, final_map)?;
                self.builder
                    .build_select(has, merged, val, "map.merge.ret")
                    .map_err(|e| format!("map merge ret select failed: {:?}", e))
            }
            "compute" | "computeIfPresent" => {
                // shortcut: the remapper runs even for an absent key in
                // computeIfPresent (the value-copy bridge has no lazy branch
                // here); upgrade if a remapper with observable side effects is
                // passed.
                let old_name = format!("__wrap_old_{}", self.string_counter);
                self.string_counter += 1;
                let old_slot = self
                    .builder
                    .build_alloca(old_ty, "wrap.compute.old")
                    .map_err(|e| format!("compute old alloca failed: {:?}", e))?;
                self.builder
                    .build_store(old_slot, old)
                    .map_err(|e| format!("compute old store failed: {:?}", e))?;
                self.locals.insert(
                    old_name.clone(),
                    super::LocalVar {
                        ptr: old_slot,
                        ty: old_ty,
                        titrate_type: Some(value_ty.name().to_string()),
                        full_type: Some(value_ty.clone()),
                        shared: false,
                        closure_sig: None,
                    },
                );
                let remapped = self.invoke_closure_expr(
                    &args[1],
                    vec![
                        args[0].clone(),
                        Expr::Identifier(old_name.clone(), crate::ast::Span::unknown()),
                    ],
                    &value_ty,
                )?;
                self.locals.remove(&old_name);
                let remapped = self.cast_value_to_type(remapped, old_ty)?;

                // A null remap removes the entry, like the `.tr` method.
                let remapped_name = format!("__wrap_new_{}", self.string_counter);
                self.string_counter += 1;
                let new_slot = self
                    .builder
                    .build_alloca(old_ty, "wrap.compute.new")
                    .map_err(|e| format!("compute new alloca failed: {:?}", e))?;
                self.builder
                    .build_store(new_slot, remapped)
                    .map_err(|e| format!("compute new store failed: {:?}", e))?;
                self.locals.insert(
                    remapped_name.clone(),
                    super::LocalVar {
                        ptr: new_slot,
                        ty: old_ty,
                        titrate_type: Some(value_ty.name().to_string()),
                        full_type: Some(value_ty.clone()),
                        shared: false,
                        closure_sig: None,
                    },
                );
                let is_null_expr = Expr::Binary(
                    Box::new(Expr::Identifier(
                        remapped_name.clone(),
                        crate::ast::Span::unknown(),
                    )),
                    crate::ast::Operator::Eq,
                    Box::new(Expr::Literal(
                        crate::ast::Literal::Null,
                        crate::ast::Span::unknown(),
                    )),
                    crate::ast::Span::unknown(),
                );
                let is_null = self.compile_expr(&is_null_expr)?;
                self.locals.remove(&remapped_name);
                let is_null = if is_null.is_int_value() {
                    let iv = is_null.into_int_value();
                    if iv.get_type().get_bit_width() == 1 {
                        iv
                    } else {
                        self.builder
                            .build_int_compare(
                                inkwell::IntPredicate::NE,
                                iv,
                                iv.get_type().const_zero(),
                                "map.compute.isnull",
                            )
                            .map_err(|e| format!("compute null cmp failed: {:?}", e))?
                    }
                } else {
                    self.context.bool_type().const_zero()
                };

                let put = self.compile_native_call_declared(
                    "HashMap_put",
                    &[map_val, key_val, remapped],
                    &[map_ty.clone(), key_ty.clone(), value_ty.clone()],
                    Some(&map_ty),
                )?;
                let removed = self.compile_native_call_declared(
                    "HashMap_remove",
                    &[map_val, key_val],
                    &[map_ty.clone(), key_ty.clone()],
                    Some(&map_ty),
                )?;
                let updated = self
                    .builder
                    .build_select(is_null, removed, put, "map.compute.updated")
                    .map_err(|e| format!("compute updated select failed: {:?}", e))?;
                let final_map = if method == "computeIfPresent" {
                    self.builder
                        .build_select(has, updated, map_val, "map.compute.final")
                        .map_err(|e| format!("compute final select failed: {:?}", e))?
                } else {
                    updated
                };
                self.store_back_member_container(obj, final_map)?;
                if method == "computeIfPresent" {
                    self.builder
                        .build_select(has, remapped, old, "map.compute.ret")
                        .map_err(|e| format!("compute ret select failed: {:?}", e))
                } else {
                    Ok(remapped)
                }
            }
            "remove" => {
                let removed = self.compile_native_call_declared(
                    "HashMap_remove",
                    &[map_val, key_val],
                    &[map_ty.clone(), key_ty.clone()],
                    Some(&map_ty),
                )?;
                let final_map = self
                    .builder
                    .build_select(has, removed, map_val, "map.remove")
                    .map_err(|e| format!("map remove select failed: {:?}", e))?;
                self.store_back_member_container(obj, final_map)?;
                Ok(old)
            }
            _ => Err(format!("HashMap wrapper method '{}' not lowered", method)),
        }
    }

    /// Lower the ArrayList stdlib wrapper methods that have no native shim
    /// (or whose native shape differs) by composing the field-level natives.
    fn compile_arraylist_wrapper_method(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let obj_ty = self.infer_expr_type(obj);
        let obj_val = self.compile_expr(obj)?;
        let elem_ty = self
            .array_element_type(obj)
            .unwrap_or_else(|| Type::simple("Variant"));
        let int_ty = Type::simple("int");
        let i32_ty = self.context.i32_type();

        let len = self
            .compile_native_call_declared(
                "ArrayList_size",
                &[obj_val],
                std::slice::from_ref(&obj_ty),
                None,
            )?;
        let len_i32 = self
            .cast_value_to_type(len, i32_ty.into())?
            .into_int_value();

        match method {
            "remove" | "pop" => {
                let raw_idx = if method == "pop" {
                    self.builder
                        .build_int_sub(len_i32, i32_ty.const_int(1, false), "al.pop.idx")
                        .map_err(|e| format!("al pop index failed: {:?}", e))?
                } else {
                    let idx = self.compile_expr(&args[0])?;
                    self.cast_value_to_type(idx, i32_ty.into())?
                        .into_int_value()
                };
                let below = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::SLT,
                        raw_idx,
                        i32_ty.const_zero(),
                        "al.idx.below",
                    )
                    .map_err(|e| format!("al idx below failed: {:?}", e))?;
                let at_or_past = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::SGE,
                        raw_idx,
                        len_i32,
                        "al.idx.past",
                    )
                    .map_err(|e| format!("al idx past failed: {:?}", e))?;
                let oob = self
                    .builder
                    .build_or(below, at_or_past, "al.idx.oob")
                    .map_err(|e| format!("al idx oob failed: {:?}", e))?;

                let parent = self
                    .builder
                    .get_insert_block()
                    .and_then(|b| b.get_parent())
                    .ok_or_else(|| "ArrayList wrapper method outside a function".to_string())?;
                let trap = self.context.append_basic_block(parent, "al.idx.trap");
                let cont = self.context.append_basic_block(parent, "al.idx.ok");
                self.builder
                    .build_conditional_branch(oob, trap, cont)
                    .map_err(|e| format!("al idx branch failed: {:?}", e))?;
                self.builder.position_at_end(trap);
                let msg = if method == "pop" {
                    "IndexError: pop from empty list"
                } else {
                    "IndexError: remove index out of bounds"
                };
                self.emit_runtime_error(msg)?;
                self.builder.position_at_end(cont);

                let item = self.compile_native_call_declared(
                    "ArrayList_get",
                    &[obj_val, raw_idx.into()],
                    &[obj_ty.clone(), int_ty.clone()],
                    Some(&elem_ty),
                )?;
                let new_list = self.compile_native_call_declared(
                    "ArrayList_removeAt",
                    &[obj_val, raw_idx.into()],
                    &[obj_ty.clone(), int_ty.clone()],
                    Some(&obj_ty),
                )?;
                self.store_back_member_container(obj, new_list)?;
                Ok(item)
            }
            "addAll" => {
                let other_ty = self.infer_expr_type(&args[0]);
                let other_elem = self
                    .array_element_type(&args[0])
                    .unwrap_or_else(|| Type::simple("Variant"));
                let other_val = self.compile_expr(&args[0])?;
                let other_len = self
                    .compile_native_call_declared(
                        "ArrayList_size",
                        &[other_val],
                        std::slice::from_ref(&other_ty),
                        None,
                    )?;
                let other_len = self
                    .cast_value_to_type(other_len, i32_ty.into())?
                    .into_int_value();
                let list_ty = obj_val.get_type();
                let list_slot = self
                    .build_entry_alloca(list_ty, "al.addall.list")
                    .map_err(|e| format!("al addall list alloca failed: {:?}", e))?;
                self.builder
                    .build_store(list_slot, obj_val)
                    .map_err(|e| format!("al addall list store failed: {:?}", e))?;
                let i_slot = self
                    .build_entry_alloca(i32_ty.into(), "al.addall.i")
                    .map_err(|e| format!("al addall i alloca failed: {:?}", e))?;
                self.builder
                    .build_store(i_slot, i32_ty.const_zero())
                    .map_err(|e| format!("al addall i store failed: {:?}", e))?;

                let parent = self
                    .builder
                    .get_insert_block()
                    .and_then(|b| b.get_parent())
                    .ok_or_else(|| "ArrayList.addAll outside a function".to_string())?;
                let cond_bb = self.context.append_basic_block(parent, "al.addall.cond");
                let body_bb = self.context.append_basic_block(parent, "al.addall.body");
                let end_bb = self.context.append_basic_block(parent, "al.addall.end");
                self.builder
                    .build_unconditional_branch(cond_bb)
                    .map_err(|e| format!("al addall branch failed: {:?}", e))?;

                self.builder.position_at_end(cond_bb);
                let i = self
                    .builder
                    .build_load(i32_ty, i_slot, "al.addall.i")
                    .map_err(|e| format!("al addall i load failed: {:?}", e))?
                    .into_int_value();
                let more = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLT, i, other_len, "al.addall.more")
                    .map_err(|e| format!("al addall compare failed: {:?}", e))?;
                self.builder
                    .build_conditional_branch(more, body_bb, end_bb)
                    .map_err(|e| format!("al addall cond branch failed: {:?}", e))?;

                self.builder.position_at_end(body_bb);
                let elem = self.compile_native_call_declared(
                    "ArrayList_get",
                    &[other_val, i.into()],
                    &[other_ty.clone(), int_ty.clone()],
                    Some(&other_elem),
                )?;
                let list = self
                    .builder
                    .build_load(list_ty, list_slot, "al.addall.list")
                    .map_err(|e| format!("al addall list load failed: {:?}", e))?;
                let grown = self.compile_native_call_declared(
                    "ArrayList_add",
                    &[list, elem],
                    &[obj_ty.clone(), other_elem.clone()],
                    Some(&obj_ty),
                )?;
                self.builder
                    .build_store(list_slot, grown)
                    .map_err(|e| format!("al addall grown store failed: {:?}", e))?;
                let next = self
                    .builder
                    .build_int_add(i, i32_ty.const_int(1, false), "al.addall.next")
                    .map_err(|e| format!("al addall next failed: {:?}", e))?;
                self.builder
                    .build_store(i_slot, next)
                    .map_err(|e| format!("al addall next store failed: {:?}", e))?;
                self.builder
                    .build_unconditional_branch(cond_bb)
                    .map_err(|e| format!("al addall loop branch failed: {:?}", e))?;

                self.builder.position_at_end(end_bb);
                let result = self
                    .builder
                    .build_load(list_ty, list_slot, "al.addall.result")
                    .map_err(|e| format!("al addall result load failed: {:?}", e))?;
                self.store_back_member_container(obj, result)?;
                Ok(result)
            }
            "lastIndexOf" => {
                let value = args[0].clone();
                let idx_slot = self
                    .build_entry_alloca(i32_ty.into(), "al.lastidx")
                    .map_err(|e| format!("al lastidx alloca failed: {:?}", e))?;
                self.builder
                    .build_store(idx_slot, i32_ty.const_all_ones())
                    .map_err(|e| format!("al lastidx store failed: {:?}", e))?;
                let i_slot = self
                    .build_entry_alloca(i32_ty.into(), "al.lastidx.i")
                    .map_err(|e| format!("al lastidx i alloca failed: {:?}", e))?;
                self.builder
                    .build_store(i_slot, i32_ty.const_zero())
                    .map_err(|e| format!("al lastidx i store failed: {:?}", e))?;
                let parent = self
                    .builder
                    .get_insert_block()
                    .and_then(|b| b.get_parent())
                    .ok_or_else(|| "ArrayList.lastIndexOf outside a function".to_string())?;
                let cond_bb = self.context.append_basic_block(parent, "al.lastidx.cond");
                let body_bb = self.context.append_basic_block(parent, "al.lastidx.body");
                let end_bb = self.context.append_basic_block(parent, "al.lastidx.end");
                self.builder
                    .build_unconditional_branch(cond_bb)
                    .map_err(|e| format!("al lastidx branch failed: {:?}", e))?;
                self.builder.position_at_end(cond_bb);
                let i = self
                    .builder
                    .build_load(i32_ty, i_slot, "al.lastidx.i")
                    .map_err(|e| format!("al lastidx i load failed: {:?}", e))?
                    .into_int_value();
                let more = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLT, i, len_i32, "al.lastidx.more")
                    .map_err(|e| format!("al lastidx compare failed: {:?}", e))?;
                self.builder
                    .build_conditional_branch(more, body_bb, end_bb)
                    .map_err(|e| format!("al lastidx cond branch failed: {:?}", e))?;
                self.builder.position_at_end(body_bb);
                let elem = self.compile_native_call_declared(
                    "ArrayList_get",
                    &[obj_val, i.into()],
                    &[obj_ty.clone(), int_ty.clone()],
                    Some(&elem_ty),
                )?;
                let temp = self.bind_temp_local(elem, &elem_ty, "al.lastidx.elem")?;
                let eq_expr = Expr::Binary(
                    Box::new(Expr::Identifier(temp.clone(), crate::ast::Span::unknown())),
                    crate::ast::Operator::Eq,
                    Box::new(value.clone()),
                    crate::ast::Span::unknown(),
                );
                let eq = self.compile_expr(&eq_expr)?;
                self.locals.remove(&temp);
                let eq_i1 = if eq.is_int_value() {
                    let iv = eq.into_int_value();
                    if iv.get_type().get_bit_width() == 1 {
                        iv
                    } else {
                        self.builder
                            .build_int_compare(
                                inkwell::IntPredicate::NE,
                                iv,
                                iv.get_type().const_zero(),
                                "al.lastidx.eq",
                            )
                            .map_err(|e| format!("al lastidx eq failed: {:?}", e))?
                    }
                } else {
                    self.context.bool_type().const_zero()
                };
                let cur = self
                    .builder
                    .build_load(i32_ty, idx_slot, "al.lastidx.cur")
                    .map_err(|e| format!("al lastidx cur load failed: {:?}", e))?
                    .into_int_value();
                let next_idx = self
                    .builder
                    .build_select(eq_i1, i, cur, "al.lastidx.sel")
                    .map_err(|e| format!("al lastidx select failed: {:?}", e))?;
                self.builder
                    .build_store(idx_slot, next_idx)
                    .map_err(|e| format!("al lastidx store failed: {:?}", e))?;
                let next_i = self
                    .builder
                    .build_int_add(i, i32_ty.const_int(1, false), "al.lastidx.next")
                    .map_err(|e| format!("al lastidx next failed: {:?}", e))?;
                self.builder
                    .build_store(i_slot, next_i)
                    .map_err(|e| format!("al lastidx next store failed: {:?}", e))?;
                self.builder
                    .build_unconditional_branch(cond_bb)
                    .map_err(|e| format!("al lastidx loop branch failed: {:?}", e))?;
                self.builder.position_at_end(end_bb);
                self.builder
                    .build_load(i32_ty, idx_slot, "al.lastidx.result")
                    .map_err(|e| format!("al lastidx result load failed: {:?}", e))
            }
            "slice" => {
                // Python-style slice on the builtin buffer. The stdlib wrapper
                // method cannot run because a builtin ArrayList has no wrapper
                // object, so lower the same index arithmetic here.
                let start_v = self.compile_expr(&args[0])?;
                let stop_v = self.compile_expr(&args[1])?;
                let step_v = self.compile_expr(&args[2])?;

                let s_slot = self.build_entry_alloca(i32_ty.into(), "al.slice.s")?;
                let e_slot = self.build_entry_alloca(i32_ty.into(), "al.slice.e")?;
                let st_slot = self.build_entry_alloca(i32_ty.into(), "al.slice.st")?;
                let i_slot = self.build_entry_alloca(i32_ty.into(), "al.slice.i")?;
                let neg_len = self
                    .builder
                    .build_int_sub(i32_ty.const_zero(), len_i32, "al.slice.neglen")
                    .map_err(|e| format!("al slice neglen failed: {:?}", e))?;
                let len_m1 = self
                    .builder
                    .build_int_sub(len_i32, i32_ty.const_int(1, false), "al.slice.lenm1")
                    .map_err(|e| format!("al slice lenm1 failed: {:?}", e))?;

                // start/stop/step are Variant slots: null means "use default".
                let start_null = self.variant_slot_is_null(start_v)?;
                let stop_null = self.variant_slot_is_null(stop_v)?;
                let step_null = self.variant_slot_is_null(step_v)?;
                let start_i = self.cast_value_to_type(start_v, i32_ty.into())?.into_int_value();
                let stop_i = self.cast_value_to_type(stop_v, i32_ty.into())?.into_int_value();
                let step_i = self.cast_value_to_type(step_v, i32_ty.into())?.into_int_value();

                let st_raw = self
                    .builder
                    .build_select(step_null, i32_ty.const_int(1, false), step_i, "al.slice.st0")
                    .map_err(|e| format!("al slice step select failed: {:?}", e))?
                    .into_int_value();
                let st_zero = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        st_raw,
                        i32_ty.const_zero(),
                        "al.slice.stzero",
                    )
                    .map_err(|e| format!("al slice step zero failed: {:?}", e))?;
                let st = self
                    .builder
                    .build_select(st_zero, i32_ty.const_int(1, false), st_raw, "al.slice.st")
                    .map_err(|e| format!("al slice step final failed: {:?}", e))?
                    .into_int_value();
                self.builder
                    .build_store(st_slot, st)
                    .map_err(|e| format!("al slice st store failed: {:?}", e))?;
                let positive = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::SGT,
                        st,
                        i32_ty.const_zero(),
                        "al.slice.pos",
                    )
                    .map_err(|e| format!("al slice pos failed: {:?}", e))?;

                // Python slice defaults: start is 0 for a positive step and
                // len-1 for a negative one.
                let s_default = self
                    .builder
                    .build_select(positive, i32_ty.const_zero(), len_m1, "al.slice.sdef")
                    .map_err(|e| format!("al slice sdef failed: {:?}", e))?;
                let s_sel = self
                    .builder
                    .build_select(start_null, s_default, start_i.into(), "al.slice.ssel")
                    .map_err(|e| format!("al slice ssel failed: {:?}", e))?
                    .into_int_value();
                let s_neg = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLT, s_sel, i32_ty.const_zero(), "al.slice.sneg")
                    .map_err(|e| format!("al slice sneg failed: {:?}", e))?;
                let s_plus = self
                    .builder
                    .build_int_add(s_sel, len_i32, "al.slice.splus")
                    .map_err(|e| format!("al slice splus failed: {:?}", e))?;
                let s_raw = self
                    .builder
                    .build_select(s_neg, s_plus, s_sel, "al.slice.raw")
                    .map_err(|e| format!("al slice sraw failed: {:?}", e))?
                    .into_int_value();
                // Negative step clamps into [-1, len-1] (a start of exactly -1
                // still yields an empty range, like Python).
                let s_low = self
                    .builder
                    .build_select(
                        self.builder.build_int_compare(inkwell::IntPredicate::SLT, s_raw, neg_len, "al.slice.slt").map_err(|e| format!("al slice slt failed: {:?}", e))?,
                        neg_len,
                        s_raw,
                        "al.slice.slow",
                    )
                    .map_err(|e| format!("al slice slow failed: {:?}", e))?
                    .into_int_value();
                let s_hi = self
                    .builder
                    .build_select(
                        self.builder.build_int_compare(inkwell::IntPredicate::SGT, s_low, len_m1, "al.slice.sgt").map_err(|e| format!("al slice sgt failed: {:?}", e))?,
                        len_m1,
                        s_low,
                        "al.slice.shi",
                    )
                    .map_err(|e| format!("al slice shi failed: {:?}", e))?
                    .into_int_value();
                let s_final = self
                    .builder
                    .build_select(positive, s_raw, s_hi, "al.slice.sfinal")
                    .map_err(|e| format!("al slice sfinal failed: {:?}", e))?
                    .into_int_value();
                self.builder
                    .build_store(s_slot, s_final)
                    .map_err(|e| format!("al slice s store failed: {:?}", e))?;

                let e_sel = self
                    .builder
                    .build_select(stop_null, len_i32, stop_i, "al.slice.esel")
                    .map_err(|e| format!("al slice esel failed: {:?}", e))?
                    .into_int_value();
                let e_neg = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLT, e_sel, i32_ty.const_zero(), "al.slice.eneg")
                    .map_err(|e| format!("al slice eneg failed: {:?}", e))?;
                let e_plus = self
                    .builder
                    .build_int_add(e_sel, len_i32, "al.slice.eplus")
                    .map_err(|e| format!("al slice eplus failed: {:?}", e))?;
                let e_adj = self
                    .builder
                    .build_select(e_neg, e_plus, e_sel, "al.slice.eadj")
                    .map_err(|e| format!("al slice eadj failed: {:?}", e))?
                    .into_int_value();
                let neg_one = i32_ty.const_all_ones();
                let e_null_neg = self
                    .builder
                    .build_and(stop_null, self.builder.build_not(positive, "al.slice.notpos").map_err(|e| format!("al slice notpos failed: {:?}", e))?, "al.slice.enegnull")
                    .map_err(|e| format!("al slice enegnull failed: {:?}", e))?;
                let e_def = self
                    .builder
                    .build_select(e_null_neg, neg_one, e_adj, "al.slice.edef")
                    .map_err(|e| format!("al slice edef failed: {:?}", e))?
                    .into_int_value();
                let e_low = self
                    .builder
                    .build_select(
                        self.builder.build_int_compare(inkwell::IntPredicate::SLT, e_def, neg_one, "al.slice.elt").map_err(|e| format!("al slice elt failed: {:?}", e))?,
                        neg_one,
                        e_def,
                        "al.slice.elow",
                    )
                    .map_err(|e| format!("al slice elow failed: {:?}", e))?
                    .into_int_value();
                let e_hi = self
                    .builder
                    .build_select(
                        self.builder.build_int_compare(inkwell::IntPredicate::SGT, e_low, len_m1, "al.slice.egt").map_err(|e| format!("al slice egt failed: {:?}", e))?,
                        len_m1,
                        e_low,
                        "al.slice.ehi",
                    )
                    .map_err(|e| format!("al slice ehi failed: {:?}", e))?
                    .into_int_value();
                let e_final = self
                    .builder
                    .build_select(positive, e_def, e_hi, "al.slice.efinal")
                    .map_err(|e| format!("al slice efinal failed: {:?}", e))?
                    .into_int_value();
                self.builder
                    .build_store(e_slot, e_final)
                    .map_err(|e| format!("al slice e store failed: {:?}", e))?;
                self.builder
                    .build_store(i_slot, s_final)
                    .map_err(|e| format!("al slice i store failed: {:?}", e))?;

                let empty = self.compile_native_call_declared(
                    "ArrayList_new",
                    &[],
                    &[],
                    Some(&obj_ty),
                )?;
                let list_ty = empty.get_type();
                let res_slot = self.build_entry_alloca(list_ty, "al.slice.res")?;
                self.builder
                    .build_store(res_slot, empty)
                    .map_err(|e| format!("al slice res store failed: {:?}", e))?;

                let parent = self
                    .builder
                    .get_insert_block()
                    .and_then(|b| b.get_parent())
                    .ok_or_else(|| "ArrayList.slice outside a function".to_string())?;
                let cond_bb = self.context.append_basic_block(parent, "al.slice.cond");
                let body_bb = self.context.append_basic_block(parent, "al.slice.body");
                let add_bb = self.context.append_basic_block(parent, "al.slice.add");
                let next_bb = self.context.append_basic_block(parent, "al.slice.next");
                let end_bb = self.context.append_basic_block(parent, "al.slice.end");
                self.builder
                    .build_unconditional_branch(cond_bb)
                    .map_err(|e| format!("al slice entry branch failed: {:?}", e))?;

                self.builder.position_at_end(cond_bb);
                let i = self
                    .builder
                    .build_load(i32_ty, i_slot, "al.slice.ic")
                    .map_err(|e| format!("al slice i load failed: {:?}", e))?
                    .into_int_value();
                let e = self
                    .builder
                    .build_load(i32_ty, e_slot, "al.slice.ec")
                    .map_err(|e| format!("al slice e load failed: {:?}", e))?
                    .into_int_value();
                let st_c = self
                    .builder
                    .build_load(i32_ty, st_slot, "al.slice.stc")
                    .map_err(|e| format!("al slice st load failed: {:?}", e))?
                    .into_int_value();
                let pos_c = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SGT, st_c, i32_ty.const_zero(), "al.slice.posc")
                    .map_err(|e| format!("al slice posc failed: {:?}", e))?;
                let lt_e = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLT, i, e, "al.slice.lte")
                    .map_err(|e| format!("al slice lte failed: {:?}", e))?;
                let lt_len = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLT, i, len_i32, "al.slice.ltlen")
                    .map_err(|e| format!("al slice ltlen failed: {:?}", e))?;
                let pos_cond = self
                    .builder
                    .build_and(lt_e, lt_len, "al.slice.poscond")
                    .map_err(|e| format!("al slice poscond failed: {:?}", e))?;
                let gt_e = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SGT, i, e, "al.slice.gte")
                    .map_err(|e| format!("al slice gte failed: {:?}", e))?;
                let ge_zero = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SGE, i, i32_ty.const_zero(), "al.slice.ge0")
                    .map_err(|e| format!("al slice ge0 failed: {:?}", e))?;
                let neg_cond = self
                    .builder
                    .build_and(gt_e, ge_zero, "al.slice.negcond")
                    .map_err(|e| format!("al slice negcond failed: {:?}", e))?;
                let more = self
                    .builder
                    .build_select(pos_c, pos_cond, neg_cond, "al.slice.more")
                    .map_err(|e| format!("al slice more failed: {:?}", e))?
                    .into_int_value();
                self.builder
                    .build_conditional_branch(more, body_bb, end_bb)
                    .map_err(|e| format!("al slice cond branch failed: {:?}", e))?;

                self.builder.position_at_end(body_bb);
                let i_b = self
                    .builder
                    .build_load(i32_ty, i_slot, "al.slice.ib")
                    .map_err(|e| format!("al slice i load b failed: {:?}", e))?
                    .into_int_value();
                let in_lo = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SGE, i_b, i32_ty.const_zero(), "al.slice.inlo")
                    .map_err(|e| format!("al slice inlo failed: {:?}", e))?;
                let in_hi = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLT, i_b, len_i32, "al.slice.inhi")
                    .map_err(|e| format!("al slice inhi failed: {:?}", e))?;
                let in_range = self
                    .builder
                    .build_and(in_lo, in_hi, "al.slice.inrange")
                    .map_err(|e| format!("al slice inrange failed: {:?}", e))?;
                self.builder
                    .build_conditional_branch(in_range, add_bb, next_bb)
                    .map_err(|e| format!("al slice body branch failed: {:?}", e))?;

                self.builder.position_at_end(add_bb);
                let i_a = self
                    .builder
                    .build_load(i32_ty, i_slot, "al.slice.ia")
                    .map_err(|e| format!("al slice i load a failed: {:?}", e))?
                    .into_int_value();
                let src_slot = match obj_val {
                    BasicValueEnum::StructValue(sv) => sv,
                    _ => return Err("ArrayList.slice receiver is not a slot".to_string()),
                };
                self.append_copied_element(res_slot, src_slot, i_a)?;
                self.builder
                    .build_unconditional_branch(next_bb)
                    .map_err(|e| format!("al slice add branch failed: {:?}", e))?;

                self.builder.position_at_end(next_bb);
                let i_n = self
                    .builder
                    .build_load(i32_ty, i_slot, "al.slice.in")
                    .map_err(|e| format!("al slice i load n failed: {:?}", e))?
                    .into_int_value();
                let st_n = self
                    .builder
                    .build_load(i32_ty, st_slot, "al.slice.stn")
                    .map_err(|e| format!("al slice st load n failed: {:?}", e))?
                    .into_int_value();
                let i_next = self
                    .builder
                    .build_int_add(i_n, st_n, "al.slice.inext")
                    .map_err(|e| format!("al slice inext failed: {:?}", e))?;
                self.builder
                    .build_store(i_slot, i_next)
                    .map_err(|e| format!("al slice i next store failed: {:?}", e))?;
                self.builder
                    .build_unconditional_branch(cond_bb)
                    .map_err(|e| format!("al slice loop branch failed: {:?}", e))?;

                self.builder.position_at_end(end_bb);
                let result = self
                    .builder
                    .build_load(list_ty, res_slot, "al.slice.result")
                    .map_err(|e| format!("al slice result load failed: {:?}", e))?;
                Ok(result)
            }
            "map" | "filter" | "forEach" => {
                let is_filter = method == "filter";
                let is_for_each = method == "forEach";
                let closure = &args[0];
                let ret_elem_ty = if is_filter {
                    Type::simple("bool")
                } else if is_for_each {
                    Type::simple("void")
                } else {
                    elem_ty.clone()
                };
                let empty = self.compile_native_call_declared(
                    "ArrayList_new",
                    &[],
                    &[],
                    Some(&obj_ty),
                )?;
                let list_ty = empty.get_type();
                let res_slot = self
                    .build_entry_alloca(list_ty, "al.res")
                    .map_err(|e| format!("al res alloca failed: {:?}", e))?;
                self.builder
                    .build_store(res_slot, empty)
                    .map_err(|e| format!("al res store failed: {:?}", e))?;
                let i_slot = self
                    .build_entry_alloca(i32_ty.into(), "al.res.i")
                    .map_err(|e| format!("al res i alloca failed: {:?}", e))?;
                self.builder
                    .build_store(i_slot, i32_ty.const_zero())
                    .map_err(|e| format!("al res i store failed: {:?}", e))?;
                let parent = self
                    .builder
                    .get_insert_block()
                    .and_then(|b| b.get_parent())
                    .ok_or_else(|| "ArrayList wrapper method outside a function".to_string())?;
                let cond_bb = self.context.append_basic_block(parent, "al.res.cond");
                let body_bb = self.context.append_basic_block(parent, "al.res.body");
                let end_bb = self.context.append_basic_block(parent, "al.res.end");
                self.builder
                    .build_unconditional_branch(cond_bb)
                    .map_err(|e| format!("al res branch failed: {:?}", e))?;
                self.builder.position_at_end(cond_bb);
                let i = self
                    .builder
                    .build_load(i32_ty, i_slot, "al.res.i")
                    .map_err(|e| format!("al res i load failed: {:?}", e))?
                    .into_int_value();
                let more = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::SLT, i, len_i32, "al.res.more")
                    .map_err(|e| format!("al res compare failed: {:?}", e))?;
                self.builder
                    .build_conditional_branch(more, body_bb, end_bb)
                    .map_err(|e| format!("al res cond branch failed: {:?}", e))?;
                self.builder.position_at_end(body_bb);
                let elem = self.compile_native_call_declared(
                    "ArrayList_get",
                    &[obj_val, i.into()],
                    &[obj_ty.clone(), int_ty.clone()],
                    Some(&elem_ty),
                )?;
                let temp = self.bind_temp_local(elem, &elem_ty, "al.res.elem")?;
                let mapped = self.invoke_closure_expr(
                    closure,
                    vec![Expr::Identifier(temp.clone(), crate::ast::Span::unknown())],
                    &ret_elem_ty,
                )?;
                self.locals.remove(&temp);
                if !is_for_each {
                    let res = self
                        .builder
                        .build_load(list_ty, res_slot, "al.res.cur")
                        .map_err(|e| format!("al res cur load failed: {:?}", e))?;
                    let to_add = if is_filter { elem } else { mapped };
                    let added = self.compile_native_call_declared(
                        "ArrayList_add",
                        &[res, to_add],
                        &[obj_ty.clone(), elem_ty.clone()],
                        Some(&obj_ty),
                    )?;
                    let chosen = if is_filter {
                        let keep = if mapped.is_int_value() {
                            let iv = mapped.into_int_value();
                            if iv.get_type().get_bit_width() == 1 {
                                iv
                            } else {
                                self.builder
                                    .build_int_compare(
                                        inkwell::IntPredicate::NE,
                                        iv,
                                        iv.get_type().const_zero(),
                                        "al.filter.keep",
                                    )
                                    .map_err(|e| format!("al filter keep failed: {:?}", e))?
                            }
                        } else {
                            self.context.bool_type().const_zero()
                        };
                        self.builder
                            .build_select(keep, added, res, "al.filter.sel")
                            .map_err(|e| format!("al filter select failed: {:?}", e))?
                    } else {
                        added
                    };
                    self.builder
                        .build_store(res_slot, chosen)
                        .map_err(|e| format!("al res chosen store failed: {:?}", e))?;
                }
                let next_i = self
                    .builder
                    .build_int_add(i, i32_ty.const_int(1, false), "al.res.next")
                    .map_err(|e| format!("al res next failed: {:?}", e))?;
                self.builder
                    .build_store(i_slot, next_i)
                    .map_err(|e| format!("al res next store failed: {:?}", e))?;
                self.builder
                    .build_unconditional_branch(cond_bb)
                    .map_err(|e| format!("al res loop branch failed: {:?}", e))?;
                self.builder.position_at_end(end_bb);
                self.builder
                    .build_load(list_ty, res_slot, "al.res.result")
                    .map_err(|e| format!("al res result load failed: {:?}", e))
            }
            _ => Err(format!("ArrayList wrapper method '{}' not lowered", method)),
        }
    }

    /// Lower `ArrayList.remove(element: T): bool` on a native container handle:
    /// scan for the first equal element and remove it by index. Mirrors the
    /// `.tr` overload the VM reaches when a `remove` argument is not an index.
    fn compile_arraylist_remove_element(
        &mut self,
        obj: &Expr,
        element: &Expr,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let obj_ty = self.infer_expr_type(obj);
        let elem_ty = self
            .array_element_type(obj)
            .unwrap_or_else(|| self.infer_expr_type(element));
        let int_ty = Type::simple("int");
        let i32_ty = self.context.i32_type();
        let bool_ty = self.context.bool_type();

        let obj_val = self.compile_expr(obj)?;
        let list_ty = obj_val.get_type();
        let len = self
            .compile_native_call_declared(
                "ArrayList_size",
                &[obj_val],
                std::slice::from_ref(&obj_ty),
                None,
            )?;
        let len = self
            .cast_value_to_type(len, i32_ty.into())?
            .into_int_value();

        let list_slot = self
            .build_entry_alloca(list_ty, "al.remove.list")
            .map_err(|e| format!("al remove list alloca failed: {:?}", e))?;
        self.builder
            .build_store(list_slot, obj_val)
            .map_err(|e| format!("al remove list store failed: {:?}", e))?;
        let i_slot = self
            .build_entry_alloca(i32_ty.into(), "al.remove.i")
            .map_err(|e| format!("al remove i alloca failed: {:?}", e))?;
        self.builder
            .build_store(i_slot, i32_ty.const_zero())
            .map_err(|e| format!("al remove i store failed: {:?}", e))?;
        let found_slot = self
            .build_entry_alloca(bool_ty.into(), "al.remove.found")
            .map_err(|e| format!("al remove found alloca failed: {:?}", e))?;
        self.builder
            .build_store(found_slot, bool_ty.const_zero())
            .map_err(|e| format!("al remove found store failed: {:?}", e))?;

        let parent = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| "ArrayList.remove(element) outside a function".to_string())?;
        let cond_bb = self.context.append_basic_block(parent, "al.remove.cond");
        let body_bb = self.context.append_basic_block(parent, "al.remove.body");
        let hit_bb = self.context.append_basic_block(parent, "al.remove.hit");
        let next_bb = self.context.append_basic_block(parent, "al.remove.next");
        let end_bb = self.context.append_basic_block(parent, "al.remove.end");
        self.builder
            .build_unconditional_branch(cond_bb)
            .map_err(|e| format!("al remove entry branch failed: {:?}", e))?;

        self.builder.position_at_end(cond_bb);
        let i = self
            .builder
            .build_load(i32_ty, i_slot, "al.remove.i")
            .map_err(|e| format!("al remove i load failed: {:?}", e))?
            .into_int_value();
        let more = self
            .builder
            .build_int_compare(inkwell::IntPredicate::SLT, i, len, "al.remove.more")
            .map_err(|e| format!("al remove compare failed: {:?}", e))?;
        self.builder
            .build_conditional_branch(more, body_bb, end_bb)
            .map_err(|e| format!("al remove cond branch failed: {:?}", e))?;

        self.builder.position_at_end(body_bb);
        let list = self
            .builder
            .build_load(list_ty, list_slot, "al.remove.list")
            .map_err(|e| format!("al remove list load failed: {:?}", e))?;
        let elem = self.compile_native_call_declared(
            "ArrayList_get",
            &[list, i.into()],
            &[obj_ty.clone(), int_ty.clone()],
            Some(&elem_ty),
        )?;
        let temp = self.bind_temp_local(elem, &elem_ty, "al.remove.elem")?;
        let eq_expr = Expr::Binary(
            Box::new(Expr::Identifier(temp.clone(), crate::ast::Span::unknown())),
            crate::ast::Operator::Eq,
            Box::new(element.clone()),
            crate::ast::Span::unknown(),
        );
        let eq = self.compile_expr(&eq_expr)?;
        self.locals.remove(&temp);
        let eq_i1 = if eq.is_int_value() {
            let iv = eq.into_int_value();
            if iv.get_type().get_bit_width() == 1 {
                iv
            } else {
                self.builder
                    .build_int_compare(
                        inkwell::IntPredicate::NE,
                        iv,
                        iv.get_type().const_zero(),
                        "al.remove.eq",
                    )
                    .map_err(|e| format!("al remove eq failed: {:?}", e))?
            }
        } else {
            bool_ty.const_zero()
        };
        self.builder
            .build_conditional_branch(eq_i1, hit_bb, next_bb)
            .map_err(|e| format!("al remove eq branch failed: {:?}", e))?;

        self.builder.position_at_end(hit_bb);
        let list = self
            .builder
            .build_load(list_ty, list_slot, "al.remove.hit.list")
            .map_err(|e| format!("al remove hit list load failed: {:?}", e))?;
        let new_list = self.compile_native_call_declared(
            "ArrayList_removeAt",
            &[list, i.into()],
            &[obj_ty.clone(), int_ty.clone()],
            Some(&obj_ty),
        )?;
        self.builder
            .build_store(list_slot, new_list)
            .map_err(|e| format!("al remove hit list store failed: {:?}", e))?;
        self.builder
            .build_store(found_slot, bool_ty.const_int(1, false))
            .map_err(|e| format!("al remove found set failed: {:?}", e))?;
        self.builder
            .build_unconditional_branch(end_bb)
            .map_err(|e| format!("al remove hit branch failed: {:?}", e))?;

        self.builder.position_at_end(next_bb);
        let next_i = self
            .builder
            .build_int_add(i, i32_ty.const_int(1, false), "al.remove.next")
            .map_err(|e| format!("al remove next failed: {:?}", e))?;
        self.builder
            .build_store(i_slot, next_i)
            .map_err(|e| format!("al remove next store failed: {:?}", e))?;
        self.builder
            .build_unconditional_branch(cond_bb)
            .map_err(|e| format!("al remove next branch failed: {:?}", e))?;

        self.builder.position_at_end(end_bb);
        let result = self
            .builder
            .build_load(bool_ty, found_slot, "al.remove.result")
            .map_err(|e| format!("al remove result load failed: {:?}", e))?;
        let final_list = self
            .builder
            .build_load(list_ty, list_slot, "al.remove.final")
            .map_err(|e| format!("al remove final load failed: {:?}", e))?;
        self.store_back_member_container(obj, final_list)?;
        Ok(result)
    }

    /// Invoke a closure-valued expression with the given argument expressions.
    /// The closure is spilled into a temporary local so the normal
    /// `compile_closure_call` path can type the indirect call.
    fn invoke_closure_expr(
        &mut self,
        closure: &Expr,
        args: Vec<Expr>,
        ret_ty: &Type,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let val = self.compile_expr(closure)?;
        let ty = val.get_type();
        let slot = self
            .builder
            .build_alloca(ty, "wrap.clo.slot")
            .map_err(|e| format!("wrap closure alloca failed: {:?}", e))?;
        self.builder
            .build_store(slot, val)
            .map_err(|e| format!("wrap closure store failed: {:?}", e))?;
        let name = format!("__wrap_closure_{}", self.string_counter);
        self.string_counter += 1;
        let params: Vec<Type> = args.iter().map(|a| self.infer_expr_type(a)).collect();
        let sig = super::ClosureSig {
            params,
            ret: ret_ty.clone(),
            returns_param: None,
        };
        self.locals.insert(
            name.clone(),
            super::LocalVar {
                ptr: slot,
                ty,
                titrate_type: Some("fn".to_string()),
                full_type: None,
                shared: false,
                closure_sig: Some(sig),
            },
        );
        let call = Expr::Call(
            Box::new(Expr::Identifier(name.clone(), crate::ast::Span::unknown())),
            args,
            vec![],
            crate::ast::Span::unknown(),
        );
        let result = self.compile_expr(&call);
        self.locals.remove(&name);
        result
    }

    /// Bind a compiled value to a synthetic local so it can be referenced by
    /// synthesized AST expressions. The caller removes the local afterwards.
    fn bind_temp_local(
        &mut self,
        val: BasicValueEnum<'ctx>,
        ty: &Type,
        name: &str,
    ) -> Result<String, String> {
        let slot = self
            .build_entry_alloca(val.get_type(), name)
            .map_err(|e| format!("bind temp alloca failed: {:?}", e))?;
        self.builder
            .build_store(slot, val)
            .map_err(|e| format!("bind temp store failed: {:?}", e))?;
        let local_name = format!("{}.{}", name, self.string_counter);
        self.string_counter += 1;
        self.locals.insert(
            local_name.clone(),
            super::LocalVar {
                ptr: slot,
                ty: val.get_type(),
                titrate_type: Some(ty.name().to_string()),
                full_type: Some(ty.clone()),
                shared: false,
                closure_sig: None,
            },
        );
        Ok(local_name)
    }

    /// Store a container mutator's result back into a field receiver. The
    /// generic specialization is registered under a mangled class name, while
    /// the receiver's inferred type still carries the source name; point the
    /// lookup at the compiled class for the duration of the store.
    fn store_back_member_container(
        &mut self,
        receiver: &Expr,
        result: BasicValueEnum<'ctx>,
    ) -> Result<(), String> {
        if let Expr::MemberAccess(base, _, _) = receiver {
            if let Expr::Identifier(name, _) = base.as_ref() {
                let original = self.locals.get(name).cloned();
                if let Some(local) = &original {
                    if let Some(full) = &local.full_type {
                        if let Ok(mangled) = self.resolve_mono_class(full) {
                            if self.class_infos.contains_key(&mangled) && mangled != full.name() {
                                let mut patched = local.clone();
                                patched.full_type = Some(Type::simple(&mangled));
                                patched.titrate_type = Some(mangled);
                                self.locals.insert(name.clone(), patched);
                                let stored = self.store_back_container(receiver, result);
                                self.locals.insert(name.clone(), local.clone());
                                return stored;
                            }
                        }
                    }
                }
            }
        }
        self.store_back_container(receiver, result)
    }

    /// After a native map/container mutator call: refresh or drop container
    /// aliases so map entries holding a by-value copy stay current.
    fn after_container_mutation(
        &mut self,
        native_name: &str,
        obj: &Expr,
        args: &[Expr],
        arg_vals: &[BasicValueEnum<'ctx>],
        arg_types: &[Type],
    ) -> Result<(), String> {
        if self.suppress_container_alias {
            return Ok(());
        }
        if native_name == "HashMap_put" && args.len() == 2 && arg_vals.len() == 3 {
            self.invalidate_map_aliases(obj, Some((arg_vals[1], &arg_types[1])), Some(&args[1]));
            self.record_container_alias(obj, arg_vals[1], &arg_types[1], &args[1])?;
        } else if matches!(
            native_name,
            "HashMap_remove"
                | "HashMap_clear"
                | "HashMap_putIfAbsent"
                | "HashMap_replace"
                | "HashMap_merge"
        ) {
            if native_name == "HashMap_clear" || arg_vals.len() < 2 {
                self.invalidate_map_aliases(obj, None, None);
            } else {
                self.invalidate_map_aliases(obj, Some((arg_vals[1], &arg_types[1])), args.get(1));
            }
        }
        Ok(())
    }

    /// Lower `ArrayList.add(index, value)` as an insert. The native
    /// `ArrayList_add` is append-only and treats its second argument as the
    /// element, so passing the index there silently stores the index instead
    /// of the value (ChainMap.push appended `0` and later crashed).
    fn compile_arraylist_insert(
        &mut self,
        obj: &Expr,
        index: &Expr,
        value: &Expr,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let obj_ty = self.infer_expr_type(obj);
        let val_ty = self.infer_expr_type(value);
        let idx_val = self.compile_expr(index)?;
        let val_val = self.compile_expr(value)?;
        // The receiver header is loaded after the arguments: `value` may grow
        // this same list, and an earlier header points at the old buffer.
        let obj_val = self.compile_expr(obj)?;
        let elem_ty = self.array_element_type(obj).unwrap_or(val_ty.clone());
        let i32_ty = self.context.i32_type();

        // Append first: this is the only native that can grow the list, and
        // it works for an empty receiver. The old get/set/add "insert" failed
        // on an empty list (set was out of bounds) and put the value after
        // the displaced element rather than before it.
        let appended = self.compile_native_call_declared(
            "ArrayList_add",
            &[obj_val, val_val],
            &[obj_ty.clone(), val_ty],
            Some(&obj_ty),
        )?;
        let len = self.compile_native_call_declared(
            "ArrayList_size",
            &[obj_val],
            std::slice::from_ref(&obj_ty),
            None,
        )?;
        let len_i32 = self.cast_value_to_type(len, i32_ty.into())?.into_int_value();
        let raw_idx = self.cast_value_to_type(idx_val, i32_ty.into())?.into_int_value();
        let below_zero = self.builder.build_int_compare(
            inkwell::IntPredicate::SLT,
            raw_idx,
            i32_ty.const_zero(),
            "insert.below",
        ).map_err(|e| format!("insert clamp compare failed: {:?}", e))?;
        let nonneg = self.builder.build_select(below_zero, i32_ty.const_zero(), raw_idx, "insert.nonneg")
            .map_err(|e| format!("insert clamp select failed: {:?}", e))?
            .into_int_value();
        let past_end = self.builder.build_int_compare(
            inkwell::IntPredicate::SGT,
            nonneg,
            len_i32,
            "insert.past",
        ).map_err(|e| format!("insert clamp upper compare failed: {:?}", e))?;
        let idx_i32 = self.builder.build_select(past_end, len_i32, nonneg, "insert.idx")
            .map_err(|e| format!("insert clamp upper select failed: {:?}", e))?
            .into_int_value();
        let list_ty = appended.get_type();
        let list_slot = self.build_entry_alloca(list_ty, "insert.list")
            .map_err(|e| format!("insert list alloca failed: {:?}", e))?;
        self.builder.build_store(list_slot, appended)
            .map_err(|e| format!("insert list store failed: {:?}", e))?;
        let j_slot = self.build_entry_alloca(i32_ty.into(), "insert.j")
            .map_err(|e| format!("insert index alloca failed: {:?}", e))?;
        self.builder.build_store(j_slot, len_i32)
            .map_err(|e| format!("insert index store failed: {:?}", e))?;

        let parent = self.builder.get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| "arraylist insert outside a function".to_string())?;
        let cond_bb = self.context.append_basic_block(parent, "insert.cond");
        let body_bb = self.context.append_basic_block(parent, "insert.body");
        let end_bb = self.context.append_basic_block(parent, "insert.end");
        self.builder.build_unconditional_branch(cond_bb)
            .map_err(|e| format!("insert branch failed: {:?}", e))?;

        self.builder.position_at_end(cond_bb);
        let j = self.builder.build_load(i32_ty, j_slot, "insert.j")
            .map_err(|e| format!("insert index load failed: {:?}", e))?
            .into_int_value();
        let more = self.builder.build_int_compare(inkwell::IntPredicate::SGT, j, idx_i32, "insert.more")
            .map_err(|e| format!("insert compare failed: {:?}", e))?;
        self.builder.build_conditional_branch(more, body_bb, end_bb)
            .map_err(|e| format!("insert conditional branch failed: {:?}", e))?;

        self.builder.position_at_end(body_bb);
        let list = self.builder.build_load(list_ty, list_slot, "insert.list")
            .map_err(|e| format!("insert list load failed: {:?}", e))?;
        let prev = self.builder.build_int_sub(j, i32_ty.const_int(1, false), "insert.prev")
            .map_err(|e| format!("insert index decrement failed: {:?}", e))?;
        let displaced = self.compile_native_call_declared(
            "ArrayList_get",
            &[list, j.into()],
            &[obj_ty.clone(), Type::simple("int")],
            Some(&elem_ty),
        )?;
        let moved = self.compile_native_call_declared(
            "ArrayList_get",
            &[list, prev.into()],
            &[obj_ty.clone(), Type::simple("int")],
            Some(&elem_ty),
        )?;
        let shifted = self.compile_native_call_declared(
            "ArrayList_set",
            &[list, j.into(), moved],
            &[obj_ty.clone(), Type::simple("int"), elem_ty.clone()],
            Some(&obj_ty),
        )?;
        let rotated = self.compile_native_call_declared(
            "ArrayList_set",
            &[shifted, prev.into(), displaced],
            &[obj_ty.clone(), Type::simple("int"), elem_ty.clone()],
            Some(&obj_ty),
        )?;
        self.builder.build_store(list_slot, rotated)
            .map_err(|e| format!("insert rotated store failed: {:?}", e))?;
        self.builder.build_store(j_slot, prev)
            .map_err(|e| format!("insert index update failed: {:?}", e))?;
        self.builder.build_unconditional_branch(cond_bb)
            .map_err(|e| format!("insert loop branch failed: {:?}", e))?;

        self.builder.position_at_end(end_bb);
        let result = self.builder.build_load(list_ty, list_slot, "insert.result")
            .map_err(|e| format!("insert result load failed: {:?}", e))?;
        self.store_back_member_container(obj, result)?;
        Ok(result)
    }

    /// Re-read a container header from its stable slot after a call's
    /// arguments have been compiled. An argument may grow the same list
    /// (`this.list.set(0, this.grow())`); a header loaded before it would
    /// still point at the old backing buffer. The VM shares the container
    /// reference and sees the growth, so reloading matches it. A receiver
    /// without a side-effect-free slot keeps the value already loaded.
    fn reload_container_slot(
        &mut self,
        obj: &Expr,
        slot: StructValue<'ctx>,
    ) -> Result<StructValue<'ctx>, String> {
        let Some(ptr) = self.pure_slot_ptr(obj)? else {
            return Ok(slot);
        };
        let reloaded = self
            .builder
            .build_load(self.container_type(), ptr, "container.reload")
            .map_err(|e| format!("container reload failed: {:?}", e))?;
        Ok(match reloaded {
            BasicValueEnum::StructValue(sv) => sv,
            _ => slot,
        })
    }

    /// Store a two-word element (Variant, nested container) into an
    /// ArrayList slot without round-tripping through the native runtime.
    ///
    /// The native bridge marshals a `{ i64, ptr }` value as a TV_ARRAY and the
    /// runtime rebuilds it by re-reading `len` TitrateValues from the pointer
    /// word. A boxed scalar `{ bits, marker }` therefore reads the marker as
    /// element data, and a class-backed Variant `{ 0, instance }` (len 0) drops
    /// its instance entirely. Writing the 16-byte payload straight into the
    /// TitrateValue slot preserves exactly what the VM stores.
    ///
    /// `add` grows the backing buffer here (malloc + memcpy) because the
    /// runtime's `ArrayList_add` would rebuild every existing element from its
    /// tag on the way in, undoing the preserved payloads.
    fn try_compile_arraylist_slot_store(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        if method == "add" && args.len() == 2 {
            return self.try_compile_arraylist_slot_insert(obj, &args[0], &args[1]);
        }
        let int_index = args.len() == 1
            && matches!(
                self.infer_expr_type(&args[0]).name(),
                "int" | "long" | "u32" | "u64" | "size" | "byte" | "short" | "u8" | "u16"
            );
        if (method == "removeAt" && args.len() == 1)
            || (method == "remove" && int_index)
            || (method == "pop" && args.is_empty())
        {
            return self.try_compile_arraylist_slot_remove(obj, method, args);
        }
        if !matches!(method, "add" | "set") {
            return Ok(None);
        }
        let (index_expr, value_expr) = match (method, args.len()) {
            ("add", 1) => (None, &args[0]),
            ("set", 2) => (Some(&args[0]), &args[1]),
            _ => return Ok(None),
        };
        // Two-word element types (Variant, nested container) cannot round-trip
        // through the native bridge. A `set` on a primitive element is also
        // lowered here: writing the TitrateValue slot in place keeps every
        // alias of the backing buffer (Span, Slice, a class field) in sync,
        // while the bridge would return a fresh array and rebind one slot only.
        let Some(elem_ty) = self.array_element_type(obj) else {
            return Ok(None);
        };
        let two_word = matches!(
            elem_ty.name(),
            "Variant" | "ArrayList" | "HashMap" | "array"
        );
        if !two_word && method != "set" {
            return Ok(None);
        }
        let obj_val = self.compile_expr(obj)?;
        let BasicValueEnum::StructValue(slot) = obj_val else {
            return Ok(None);
        };
        if slot.get_type().count_fields() != 2 {
            return Ok(None);
        }
        // Arguments run before the header is used: an argument (or index) may
        // grow this same list, so the header loaded above can be stale.
        let index_val = match index_expr {
            Some(index_expr) => Some(self.compile_expr(index_expr)?),
            None => None,
        };
        let raw = self.compile_expr(value_expr)?;
        let slot = self.reload_container_slot(obj, slot)?;
        let (value, tag) = if two_word {
            let slot_ty = super::types::llvm_type(self.context, &Type::simple(elem_ty.name()))?;
            let value = if raw.is_struct_value() {
                raw
            } else if raw.is_pointer_value() {
                // Object (or null) shape: { 0, object } so the instance word stays
                // in the payload's second word, matching a class-backed Variant.
                let base = slot_ty.into_struct_type().const_zero();
                let with_ptr = self
                    .builder
                    .build_insert_value(base, raw.into_pointer_value(), 1, "slot.obj")
                    .map_err(|e| format!("slot object insert failed: {:?}", e))?;
                match with_ptr {
                    inkwell::values::AggregateValueEnum::StructValue(sv) => sv.into(),
                    _ => return Err("codegen: Variant object slot is not a struct".to_string()),
                }
            } else {
                self.cast_value_to_type(raw, slot_ty)?
            };
            let i32_ty = self.context.i32_type();
            let tag = if matches!(elem_ty.name(), "ArrayList" | "HashMap" | "array") {
                // A nested container's payload is a TitrateArray of tagged
                // elements; TV_INT would truncate it to its length word when
                // the value crosses the native runtime (HashMap_put/get).
                i32_ty.const_int(native_bridge::TV_ARRAY as u64, false)
            } else if elem_ty.name() == "Variant" {
                // The element slot is dynamic, but the value's static type is
                // often concrete. Tagging every Variant as TV_INT made the
                // runtime decode a string payload as its length word and a
                // double as an int.
                let value_ty = self.infer_expr_type(value_expr);
                // A cast from a numeric source is never null, even when its
                // payload word is zero: tag it TV_INT so the read side
                // re-marks it instead of decoding it as a null slot.
                let numeric_cast = match value_expr {
                    Expr::Cast(inner, _, _) => matches!(
                        self.infer_expr_type(inner).name(),
                        "int" | "long" | "short" | "byte" | "u8" | "u16" | "u32" | "u64"
                            | "size" | "char"
                    ),
                    _ => false,
                };
                if numeric_cast {
                    i32_ty.const_int(native_bridge::TV_INT as u64, false)
                } else {
                match value_ty.name() {
                    "array" | "ArrayList" | "HashMap" => {
                        i32_ty.const_int(native_bridge::TV_ARRAY as u64, false)
                    }
                    "Variant" | "unknown" => {
                        // Erased type: decide from the payload at runtime.
                        // Dereferencing the payload word is not safe here (a
                        // boxed double's bits look like a non-null pointer),
                        // so consult the runtime container registry instead:
                        // it resolves handle ids and backing-store pointers
                        // without touching memory.
                        let sv = value.into_struct_value();
                        let len = self
                            .builder
                            .build_extract_value(sv, 0, "slot.tag.len")
                            .map_err(|e| format!("slot tag len extract failed: {:?}", e))?
                            .into_int_value();
                        let data = self
                            .builder
                            .build_extract_value(sv, 1, "slot.tag.data")
                            .map_err(|e| format!("slot tag data extract failed: {:?}", e))?
                            .into_pointer_value();
                        let i64_ty = self.context.i64_type();
                        let data_bits = self
                            .builder
                            .build_ptr_to_int(data, i64_ty, "slot.tag.bits")
                            .map_err(|e| format!("slot tag bits failed: {:?}", e))?;
                        let tv_len = native_bridge::marshal_to_titrate(
                            self.context,
                            &self.builder,
                            len.into(),
                            &Type::simple("long"),
                        )?;
                        let tv_data = native_bridge::marshal_to_titrate(
                            self.context,
                            &self.builder,
                            data_bits.into(),
                            &Type::simple("long"),
                        )?;
                        let kind_tv = native_bridge::emit_native_call_tv(
                            self.context,
                            &self.builder,
                            &self.module,
                            "Container_kind",
                            &[tv_len, tv_data],
                        )?;
                        let kind = native_bridge::unmarshal_from_titrate_declared(
                            self.context,
                            &self.builder,
                            kind_tv,
                            &Type::simple("int"),
                            Some(&Type::simple("int")),
                        )?
                        .into_int_value();
                        let is_container = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::NE,
                                kind,
                                i32_ty.const_zero(),
                                "slot.tag.container",
                            )
                            .map_err(|e| format!("slot tag container compare failed: {:?}", e))?;
                        // A zero head and null data word is the canonical
                        // null slot. Tagging it TV_INT made `== null` false
                        // and `as int` read it as the number 0.
                        let len_zero = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                len,
                                len.get_type().const_zero(),
                                "slot.tag.len.zero",
                            )
                            .map_err(|e| format!("slot tag len zero failed: {:?}", e))?;
                        let data_null = self
                            .builder
                            .build_is_null(data, "slot.tag.data.null")
                            .map_err(|e| format!("slot tag data null failed: {:?}", e))?;
                        let is_null = self
                            .builder
                            .build_and(len_zero, data_null, "slot.tag.isnull")
                            .map_err(|e| format!("slot tag isnull and failed: {:?}", e))?;
                        let non_container = self
                            .builder
                            .build_select(
                                is_container,
                                i32_ty.const_int(native_bridge::TV_ARRAY as u64, false),
                                i32_ty.const_int(native_bridge::TV_INT as u64, false),
                                "slot.tag.select",
                            )
                            .map_err(|e| format!("slot tag select failed: {:?}", e))?
                            .into_int_value();
                        self.builder
                            .build_select(
                                is_null,
                                i32_ty.const_int(native_bridge::TV_NULL as u64, false),
                                non_container,
                                "slot.tag.null.select",
                            )
                            .map_err(|e| format!("slot tag null select failed: {:?}", e))?
                            .into_int_value()
                    }
                    other => i32_ty.const_int(Self::native_tag_for_elem(other) as u64, false),
                }
                }
            } else {
                i32_ty.const_int(native_bridge::TV_INT as u64, false)
            };
            (value, tag)
        } else {
            let want = super::types::llvm_type(self.context, &elem_ty)?;
            let value = self.cast_value_to_type(raw, want)?;
            let tag = self
                .context
                .i32_type()
                .const_int(Self::native_tag_for_elem(elem_ty.name()) as u64, false);
            (value, tag)
        };
        let i64_ty = self.context.i64_type();
        let i8_ptr = self.context.ptr_type(inkwell::AddressSpace::default());

        let container = match index_val {
            Some(index) => {
                let index = self.cast_value_to_type(index, i64_ty.into())?.into_int_value();
                let len = self
                    .builder
                    .build_extract_value(slot, 0, "slot.set.len")
                    .map_err(|e| format!("slot set len extract failed: {:?}", e))?
                    .into_int_value();
                // Out-of-range writes would corrupt the heap; the VM reports
                // an error, so skip the store instead.
                let in_bounds = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::ULT, index, len, "slot.set.bounds")
                    .map_err(|e| format!("slot set bounds compare failed: {:?}", e))?;
                let parent = self
                    .builder
                    .get_insert_block()
                    .and_then(|b| b.get_parent())
                    .ok_or_else(|| "arraylist set outside a function".to_string())?;
                let store_bb = self.context.append_basic_block(parent, "slot.set.store");
                let cont_bb = self.context.append_basic_block(parent, "slot.set.cont");
                self.builder
                    .build_conditional_branch(in_bounds, store_bb, cont_bb)
                    .map_err(|e| format!("slot set branch failed: {:?}", e))?;
                self.builder.position_at_end(store_bb);
                self.store_slot_element(slot, index, value, tag)?;
                self.builder
                    .build_unconditional_branch(cont_bb)
                    .map_err(|e| format!("slot set cont branch failed: {:?}", e))?;
                self.builder.position_at_end(cont_bb);
                // The element write happened in place through this slot. Any
                // map/list entry holding a by-value copy of this container must
                // be refreshed with the (unchanged) header so it points at the
                // same backing buffer; otherwise reads through the entry miss
                // the write.
                if let Some(key) = self.container_slot_key(obj) {
                    self.propagate_container_aliases(&key, slot.into(), 0)?;
                }
                slot
            }
            None => {
                let old_len = self
                    .builder
                    .build_extract_value(slot, 0, "slot.add.len")
                    .map_err(|e| format!("slot add len extract failed: {:?}", e))?
                    .into_int_value();
                let old_data = self
                    .builder
                    .build_extract_value(slot, 1, "slot.add.data")
                    .map_err(|e| format!("slot add data extract failed: {:?}", e))?
                    .into_pointer_value();
                let new_len = self
                    .builder
                    .build_int_add(old_len, i64_ty.const_int(1, false), "slot.add.newlen")
                    .map_err(|e| format!("slot add newlen failed: {:?}", e))?;
                let bytes = self
                    .builder
                    .build_int_mul(new_len, i64_ty.const_int(24, false), "slot.add.bytes")
                    .map_err(|e| format!("slot add bytes failed: {:?}", e))?;
                let malloc_fn = self.get_function("titrate_malloc")?;
                let raw = self
                    .builder
                    .build_call(malloc_fn, &[bytes.into()], "slot.add.alloc")
                    .map_err(|e| format!("slot add malloc failed: {:?}", e))?;
                let new_data = match raw.try_as_basic_value() {
                    inkwell::values::ValueKind::Basic(v) => v.into_pointer_value(),
                    _ => return Err("codegen: titrate_malloc returned no value".to_string()),
                };
                // Copy the existing elements verbatim; skip the copy when the
                // list is empty so memcpy never sees a null source.
                let has_old = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::UGT,
                        old_len,
                        i64_ty.const_zero(),
                        "slot.add.hasold",
                    )
                    .map_err(|e| format!("slot add hasold failed: {:?}", e))?;
                let parent = self
                    .builder
                    .get_insert_block()
                    .and_then(|b| b.get_parent())
                    .ok_or_else(|| "arraylist add outside a function".to_string())?;
                let copy_bb = self.context.append_basic_block(parent, "slot.add.copy");
                let cont_bb = self.context.append_basic_block(parent, "slot.add.cont");
                self.builder
                    .build_conditional_branch(has_old, copy_bb, cont_bb)
                    .map_err(|e| format!("slot add branch failed: {:?}", e))?;
                self.builder.position_at_end(copy_bb);
                let old_bytes = self
                    .builder
                    .build_int_mul(old_len, i64_ty.const_int(24, false), "slot.add.oldbytes")
                    .map_err(|e| format!("slot add oldbytes failed: {:?}", e))?;
                let memcpy_ty = self.context.void_type().fn_type(
                    &[i8_ptr.into(), i8_ptr.into(), i64_ty.into(), self.context.bool_type().into()],
                    false,
                );
                let memcpy_fn = self
                    .module
                    .get_function("llvm.memcpy.p0.p0.i64")
                    .unwrap_or_else(|| {
                        self.module.add_function(
                            "llvm.memcpy.p0.p0.i64",
                            memcpy_ty,
                            Some(inkwell::module::Linkage::External),
                        )
                    });
                self.builder
                    .build_call(
                        memcpy_fn,
                        &[
                            new_data.into(),
                            old_data.into(),
                            old_bytes.into(),
                            self.context.bool_type().const_zero().into(),
                        ],
                        "slot.add.memcpy",
                    )
                    .map_err(|e| format!("slot add memcpy failed: {:?}", e))?;
                self.builder
                    .build_unconditional_branch(cont_bb)
                    .map_err(|e| format!("slot add cont branch failed: {:?}", e))?;
                self.builder.position_at_end(cont_bb);
                let new_slot = self
                    .builder
                    .build_insert_value(slot, new_len, 0, "slot.add.slot.len")
                    .map_err(|e| format!("slot add slot len failed: {:?}", e))?;
                let new_slot = self
                    .builder
                    .build_insert_value(new_slot, new_data, 1, "slot.add.slot.data")
                    .map_err(|e| format!("slot add slot data failed: {:?}", e))?;
                let new_slot = match new_slot {
                    inkwell::values::AggregateValueEnum::StructValue(sv) => sv,
                    _ => return Err("codegen: ArrayList.add slot is not a struct".to_string()),
                };
                self.store_slot_element(new_slot, old_len, value, tag)?;
                self.store_back_member_container(obj, new_slot.into())?;
                new_slot
            }
        };
        Ok(Some(container.into()))
    }

    /// Write one element into an ArrayList's TitrateValue slot. Two-word
    /// elements use TV_INT so `compile_array_get_variant` returns the payload
    /// words unchanged instead of rebuilding them from an object pointer;
    /// primitive elements carry their real runtime tag.
    pub(super) fn store_slot_element(
        &mut self,
        container: StructValue<'ctx>,
        index: IntValue<'ctx>,
        value: BasicValueEnum<'ctx>,
        tag: IntValue<'ctx>,
    ) -> Result<(), String> {
        let i64_ty = self.context.i64_type();
        let byte_ty = self.context.i8_type();
        let data = self
            .builder
            .build_extract_value(container, 1, "slot.data")
            .map_err(|e| format!("slot data extract failed: {:?}", e))?
            .into_pointer_value();
        let offset = self
            .builder
            .build_int_mul(index, i64_ty.const_int(24, false), "slot.offset")
            .map_err(|e| format!("slot offset failed: {:?}", e))?;
        let elem_ptr = unsafe { self.builder.build_gep(byte_ty, data, &[offset], "slot.elem") }
            .map_err(|e| format!("slot element gep failed: {:?}", e))?;
        self.builder
            .build_store(elem_ptr, tag)
            .map_err(|e| format!("slot tag store failed: {:?}", e))?;
        let payload_ptr = unsafe {
            self.builder.build_gep(byte_ty, elem_ptr, &[i64_ty.const_int(8, false)], "slot.payload")
        }
        .map_err(|e| format!("slot payload gep failed: {:?}", e))?;
        self.builder
            .build_store(payload_ptr, value)
            .map_err(|e| format!("slot payload store failed: {:?}", e))?;
        Ok(())
    }

    /// `build_this_call_args` with Variant-aware argument shaping: a class
    /// instance passed to a `Variant` parameter is boxed as `{ 0, object }`
    /// instead of failing the pointer -> struct coercion.
    fn build_method_call_args(
        &mut self,
        callee: inkwell::values::FunctionValue<'ctx>,
        params: Option<&[Type]>,
        args: &[Expr],
    ) -> Result<Vec<BasicValueEnum<'ctx>>, String> {
        let llvm_params = callee.get_type().get_param_types();
        let mut arg_vals = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            let declared_llvm = llvm_params
                .get(i + 1)
                .copied()
                .and_then(super::vtable::basic_metadata_to_basic_type);
            let v = if let Some(ty) = params.and_then(|p| p.get(i)) {
                Self::meta_to_basic(self.shape_variant_arg(arg, Some(ty), declared_llvm)?)?
            } else if declared_llvm.is_some_and(|t| t.is_pointer_type())
                && Self::is_shared_container_ty(&self.infer_expr_type(arg))
            {
                self.container_slot_ptr(arg)?.into()
            } else {
                self.compile_expr(arg)?
            };
            let shaped = match declared_llvm {
                Some(ty) => super::vtable::coerce_call_arg(self.context, &self.builder, v, ty)?,
                None => v,
            };
            arg_vals.push(shaped);
        }
        Ok(arg_vals)
    }

    /// Runtime `null` test for a Variant slot: both words zero. A boxed scalar
    /// keeps a non-null marker second word, so only a real null matches.
    fn variant_slot_is_null(
        &mut self,
        v: BasicValueEnum<'ctx>,
    ) -> Result<IntValue<'ctx>, String> {
        // A null literal lowers to a bare null pointer.
        if let BasicValueEnum::PointerValue(p) = v {
            if p.is_null() {
                return Ok(self.context.bool_type().const_all_ones());
            }
        }
        if let BasicValueEnum::StructValue(sv) = v {
            if sv.get_type().count_fields() == 2 {
                let f0 = self
                    .builder
                    .build_extract_value(sv, 0, "var.null.f0")
                    .map_err(|e| format!("variant null f0 failed: {:?}", e))?
                    .into_int_value();
                let f1 = self
                    .builder
                    .build_extract_value(sv, 1, "var.null.f1")
                    .map_err(|e| format!("variant null f1 failed: {:?}", e))?
                    .into_pointer_value();
                let zero = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        f0,
                        f0.get_type().const_zero(),
                        "var.null.zero",
                    )
                    .map_err(|e| format!("variant null zero failed: {:?}", e))?;
                let null_ptr = self
                    .builder
                    .build_is_null(f1, "var.null.ptr")
                    .map_err(|e| format!("variant null ptr failed: {:?}", e))?;
                return self
                    .builder
                    .build_and(zero, null_ptr, "var.null")
                    .map_err(|e| format!("variant null and failed: {:?}", e));
            }
        }
        Ok(self.context.bool_type().const_zero())
    }

    /// Append the `index`-th element of `src` to a `{ len, ptr }` slot by
    /// copying the full 24-byte TitrateValue. Reconstructing the element from
    /// its payload would lose the runtime tag (a string would read as an int).
    fn append_copied_element(
        &mut self,
        slot_ptr: PointerValue<'ctx>,
        src: StructValue<'ctx>,
        index: IntValue<'ctx>,
    ) -> Result<(), String> {
        let cont_ty = self.container_type();
        let i64_ty = self.context.i64_type();
        let byte_ty = self.context.i8_type();
        let cur = self
            .builder
            .build_load(cont_ty, slot_ptr, "app.cur")
            .map_err(|e| format!("append load failed: {:?}", e))?
            .into_struct_value();
        let len = self
            .builder
            .build_extract_value(cur, 0, "app.len")
            .map_err(|e| format!("append len failed: {:?}", e))?
            .into_int_value();
        let data = self
            .builder
            .build_extract_value(cur, 1, "app.data")
            .map_err(|e| format!("append data failed: {:?}", e))?
            .into_pointer_value();
        let src_data = self
            .builder
            .build_extract_value(src, 1, "app.src.data")
            .map_err(|e| format!("append src data failed: {:?}", e))?
            .into_pointer_value();
        let new_len = self
            .builder
            .build_int_add(len, i64_ty.const_int(1, false), "app.newlen")
            .map_err(|e| format!("append newlen failed: {:?}", e))?;
        let stride = i64_ty.const_int(24, false);
        let bytes = self
            .builder
            .build_int_mul(new_len, stride, "app.bytes")
            .map_err(|e| format!("append bytes failed: {:?}", e))?;
        let malloc_fn = self.get_function("titrate_malloc")?;
        let raw = self
            .builder
            .build_call(malloc_fn, &[bytes.into()], "app.alloc")
            .map_err(|e| format!("append malloc failed: {:?}", e))?;
        let new_data = match raw.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => v.into_pointer_value(),
            _ => return Err("codegen: titrate_malloc returned no value".to_string()),
        };
        let old_bytes = self
            .builder
            .build_int_mul(len, stride, "app.oldbytes")
            .map_err(|e| format!("append oldbytes failed: {:?}", e))?;
        self.emit_memcpy_guarded(new_data, data, old_bytes, "app.copy")?;
        let idx64 = self
            .builder
            .build_int_s_extend(index, i64_ty, "app.idx")
            .map_err(|e| format!("append idx cast failed: {:?}", e))?;
        let src_off = self
            .builder
            .build_int_mul(idx64, stride, "app.src.off")
            .map_err(|e| format!("append src off failed: {:?}", e))?;
        let src_elem = unsafe { self.builder.build_gep(byte_ty, src_data, &[src_off], "app.src.elem") }
            .map_err(|e| format!("append src elem gep failed: {:?}", e))?;
        let dst_off = self
            .builder
            .build_int_mul(len, stride, "app.dst.off")
            .map_err(|e| format!("append dst off failed: {:?}", e))?;
        let dst_elem = unsafe { self.builder.build_gep(byte_ty, new_data, &[dst_off], "app.dst.elem") }
            .map_err(|e| format!("append dst elem gep failed: {:?}", e))?;
        self.emit_memcpy_guarded(dst_elem, src_elem, stride, "app.elem.copy")?;
        let new_slot = self
            .builder
            .build_insert_value(cur, new_len, 0, "app.slot.len")
            .map_err(|e| format!("append slot len failed: {:?}", e))?;
        let new_slot = self
            .builder
            .build_insert_value(new_slot, new_data, 1, "app.slot.data")
            .map_err(|e| format!("append slot data failed: {:?}", e))?;
        let new_slot = match new_slot {
            inkwell::values::AggregateValueEnum::StructValue(sv) => sv,
            _ => return Err("codegen: append slot is not a struct".to_string()),
        };
        self.builder
            .build_store(slot_ptr, new_slot)
            .map_err(|e| format!("append slot store failed: {:?}", e))?;
        Ok(())
    }

    /// Runtime TitrateValue tag for a primitive element type.
    fn native_tag_for_elem(name: &str) -> i32 {
        match name {
            "bool" => native_bridge::TV_BOOL,
            "byte" => native_bridge::TV_BYTE,
            "short" => native_bridge::TV_SHORT,
            "int" | "u8" | "u16" | "u32" => native_bridge::TV_INT,
            "long" | "u64" | "size" => native_bridge::TV_LONG,
            "float" => native_bridge::TV_FLOAT,
            "double" => native_bridge::TV_DOUBLE,
            "half" => native_bridge::TV_HALF,
            "quad" => native_bridge::TV_QUAD,
            "char" => native_bridge::TV_CHAR,
            "string" => native_bridge::TV_STRING,
            // A null literal infers `null`/`void`; carrying it as TV_INT made
            // the element read back as the number 0 instead of null.
            "void" | "null" => native_bridge::TV_NULL,
            _ => native_bridge::TV_INT,
        }
    }

    /// Coerce a value expression to the two-word slot of `elem_ty`: structs
    /// pass through, object pointers become `{ 0, object }`, scalars are boxed.
    fn coerce_slot_value(
        &mut self,
        elem_ty: &Type,
        value_expr: &Expr,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let raw = self.compile_expr(value_expr)?;
        if raw.is_struct_value() {
            return Ok(raw);
        }
        let slot_ty = super::types::llvm_type(self.context, &Type::simple(elem_ty.name()))?;
        if raw.is_pointer_value() {
            let base = slot_ty.into_struct_type().const_zero();
            let with_ptr = self
                .builder
                .build_insert_value(base, raw.into_pointer_value(), 1, "slot.obj")
                .map_err(|e| format!("slot object insert failed: {:?}", e))?;
            return match with_ptr {
                inkwell::values::AggregateValueEnum::StructValue(sv) => Ok(sv.into()),
                _ => Err("codegen: Variant object slot is not a struct".to_string()),
            };
        }
        self.cast_value_to_type(raw, slot_ty)
    }

    /// Insert `value` at `index` in an ArrayList of two-word elements by
    /// reallocating the backing buffer and moving the tail entries.
    fn try_compile_arraylist_slot_insert(
        &mut self,
        obj: &Expr,
        index_expr: &Expr,
        value_expr: &Expr,
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let Some(elem_ty) = self.array_element_type(obj) else {
            return Ok(None);
        };
        if !matches!(elem_ty.name(), "Variant" | "ArrayList" | "HashMap" | "array") {
            return Ok(None);
        }
        let obj_val = self.compile_expr(obj)?;
        let BasicValueEnum::StructValue(slot) = obj_val else {
            return Ok(None);
        };
        if slot.get_type().count_fields() != 2 {
            return Ok(None);
        }
        let i64_ty = self.context.i64_type();
        let byte_ty = self.context.i8_type();
        let index = self.slot_index(index_expr)?;
        let value = self.coerce_slot_value(&elem_ty, value_expr)?;
        let slot = self.reload_container_slot(obj, slot)?;
        let old_len = self
            .builder
            .build_extract_value(slot, 0, "slot.ins.len")
            .map_err(|e| format!("slot insert len failed: {:?}", e))?
            .into_int_value();
        let old_data = self
            .builder
            .build_extract_value(slot, 1, "slot.ins.data")
            .map_err(|e| format!("slot insert data failed: {:?}", e))?
            .into_pointer_value();
        let index = self.clamp_index(index, i64_ty.const_zero(), old_len, "slot.ins.idx")?;
        let stride = i64_ty.const_int(24, false);
        let new_len = self
            .builder
            .build_int_add(old_len, i64_ty.const_int(1, false), "slot.ins.newlen")
            .map_err(|e| format!("slot insert newlen failed: {:?}", e))?;
        let alloc_bytes = self
            .builder
            .build_int_mul(new_len, stride, "slot.ins.bytes")
            .map_err(|e| format!("slot insert bytes failed: {:?}", e))?;
        let malloc_fn = self.get_function("titrate_malloc")?;
        let raw = self
            .builder
            .build_call(malloc_fn, &[alloc_bytes.into()], "slot.ins.alloc")
            .map_err(|e| format!("slot insert malloc failed: {:?}", e))?;
        let new_data = match raw.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => v.into_pointer_value(),
            _ => return Err("codegen: titrate_malloc returned no value".to_string()),
        };
        // Prefix [0..index) stays put.
        let prefix_bytes = self
            .builder
            .build_int_mul(index, stride, "slot.ins.prefix")
            .map_err(|e| format!("slot insert prefix bytes failed: {:?}", e))?;
        self.emit_memcpy_guarded(new_data, old_data, prefix_bytes, "slot.ins.prefix")?;
        // Tail [index..old_len) shifts one entry right.
        let src_off = self
            .builder
            .build_int_mul(index, stride, "slot.ins.src.off")
            .map_err(|e| format!("slot insert src off failed: {:?}", e))?;
        let next = self
            .builder
            .build_int_add(index, i64_ty.const_int(1, false), "slot.ins.next")
            .map_err(|e| format!("slot insert next failed: {:?}", e))?;
        let dst_off = self
            .builder
            .build_int_mul(next, stride, "slot.ins.dst.off")
            .map_err(|e| format!("slot insert dst off failed: {:?}", e))?;
        let tail = self
            .builder
            .build_int_sub(old_len, index, "slot.ins.tail")
            .map_err(|e| format!("slot insert tail failed: {:?}", e))?;
        let tail_bytes = self
            .builder
            .build_int_mul(tail, stride, "slot.ins.tail.bytes")
            .map_err(|e| format!("slot insert tail bytes failed: {:?}", e))?;
        let src = unsafe { self.builder.build_gep(byte_ty, old_data, &[src_off], "slot.ins.src") }
            .map_err(|e| format!("slot insert src gep failed: {:?}", e))?;
        let dst = unsafe { self.builder.build_gep(byte_ty, new_data, &[dst_off], "slot.ins.dst") }
            .map_err(|e| format!("slot insert dst gep failed: {:?}", e))?;
        self.emit_memmove_guarded(dst, src, tail_bytes, "slot.ins.tail")?;
        let new_slot = self
            .builder
            .build_insert_value(slot, new_len, 0, "slot.ins.slot.len")
            .map_err(|e| format!("slot insert slot len failed: {:?}", e))?;
        let new_slot = self
            .builder
            .build_insert_value(new_slot, new_data, 1, "slot.ins.slot.data")
            .map_err(|e| format!("slot insert slot data failed: {:?}", e))?;
        let new_slot = match new_slot {
            inkwell::values::AggregateValueEnum::StructValue(sv) => sv,
            _ => return Err("codegen: ArrayList insert slot is not a struct".to_string()),
        };
        self.store_slot_element(
            new_slot,
            index,
            value,
            self.context
                .i32_type()
                .const_int(native_bridge::TV_INT as u64, false),
        )?;
        self.store_back_member_container(obj, new_slot.into())?;
        Ok(Some(new_slot.into()))
    }

    /// Remove an element (by index, or the last one for `pop`) from an
    /// ArrayList of two-word elements and return the removed slot.
    fn try_compile_arraylist_slot_remove(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let Some(elem_ty) = self.array_element_type(obj) else {
            return Ok(None);
        };
        if !matches!(elem_ty.name(), "Variant" | "ArrayList" | "HashMap" | "array") {
            return Ok(None);
        }
        let obj_val = self.compile_expr(obj)?;
        let BasicValueEnum::StructValue(slot) = obj_val else {
            return Ok(None);
        };
        if slot.get_type().count_fields() != 2 {
            return Ok(None);
        }
        let i64_ty = self.context.i64_type();
        let byte_ty = self.context.i8_type();
        let old_len = self
            .builder
            .build_extract_value(slot, 0, "slot.rem.len")
            .map_err(|e| format!("slot remove len failed: {:?}", e))?
            .into_int_value();
        let data = self
            .builder
            .build_extract_value(slot, 1, "slot.rem.data")
            .map_err(|e| format!("slot remove data failed: {:?}", e))?
            .into_pointer_value();
        // An empty list has no element to remove; a negative index would
        // otherwise move memory before the buffer.
        let has_elems = self
            .builder
            .build_int_compare(
                inkwell::IntPredicate::UGT,
                old_len,
                i64_ty.const_zero(),
                "slot.rem.nonempty",
            )
            .map_err(|e| format!("slot remove nonempty failed: {:?}", e))?;
        let parent = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| "arraylist remove outside a function".to_string())?;
        let prev_bb = self
            .builder
            .get_insert_block()
            .ok_or_else(|| "arraylist remove lost its block".to_string())?;
        let do_bb = self.context.append_basic_block(parent, "slot.rem.do");
        let done_bb = self.context.append_basic_block(parent, "slot.rem.done");
        self.builder
            .build_conditional_branch(has_elems, do_bb, done_bb)
            .map_err(|e| format!("slot remove nonempty branch failed: {:?}", e))?;
        self.builder.position_at_end(do_bb);
        let last = self
            .builder
            .build_int_sub(old_len, i64_ty.const_int(1, false), "slot.rem.last")
            .map_err(|e| format!("slot remove last failed: {:?}", e))?;
        let index = if method == "pop" {
            last
        } else {
            let index = self.slot_index(&args[0])?;
            self.clamp_index(index, i64_ty.const_zero(), last, "slot.rem.idx")?
        };
        let stride = i64_ty.const_int(24, false);
        let payload_off = self
            .builder
            .build_int_mul(index, stride, "slot.rem.off")
            .map_err(|e| format!("slot remove offset failed: {:?}", e))?;
        let elem = unsafe { self.builder.build_gep(byte_ty, data, &[payload_off], "slot.rem.elem") }
            .map_err(|e| format!("slot remove elem gep failed: {:?}", e))?;
        let payload_ptr = unsafe {
            self.builder.build_gep(byte_ty, elem, &[i64_ty.const_int(8, false)], "slot.rem.payload")
        }
        .map_err(|e| format!("slot remove payload gep failed: {:?}", e))?;
        let removed = self
            .builder
            .build_load(self.container_type(), payload_ptr, "slot.rem.value")
            .map_err(|e| format!("slot remove value load failed: {:?}", e))?;
        let next = self
            .builder
            .build_int_add(index, i64_ty.const_int(1, false), "slot.rem.next")
            .map_err(|e| format!("slot remove next failed: {:?}", e))?;
        let src_off = self
            .builder
            .build_int_mul(next, stride, "slot.rem.src.off")
            .map_err(|e| format!("slot remove src off failed: {:?}", e))?;
        let tail = self
            .builder
            .build_int_sub(last, index, "slot.rem.tail")
            .map_err(|e| format!("slot remove tail failed: {:?}", e))?;
        let tail_bytes = self
            .builder
            .build_int_mul(tail, stride, "slot.rem.tail.bytes")
            .map_err(|e| format!("slot remove tail bytes failed: {:?}", e))?;
        let dst = unsafe { self.builder.build_gep(byte_ty, data, &[payload_off], "slot.rem.dst") }
            .map_err(|e| format!("slot remove dst gep failed: {:?}", e))?;
        let src = unsafe { self.builder.build_gep(byte_ty, data, &[src_off], "slot.rem.src") }
            .map_err(|e| format!("slot remove src gep failed: {:?}", e))?;
        self.emit_memmove_guarded(dst, src, tail_bytes, "slot.rem.tail")?;
        let new_slot = self
            .builder
            .build_insert_value(slot, last, 0, "slot.rem.slot")
            .map_err(|e| format!("slot remove slot failed: {:?}", e))?;
        let new_slot = match new_slot {
            inkwell::values::AggregateValueEnum::StructValue(sv) => sv,
            _ => return Err("codegen: ArrayList remove slot is not a struct".to_string()),
        };
        self.store_back_member_container(obj, new_slot.into())?;
        let do_end = self
            .builder
            .get_insert_block()
            .ok_or_else(|| "arraylist remove lost its do block".to_string())?;
        self.builder
            .build_unconditional_branch(done_bb)
            .map_err(|e| format!("slot remove done branch failed: {:?}", e))?;
        self.builder.position_at_end(done_bb);
        let phi = self
            .builder
            .build_phi(self.container_type(), "slot.rem.result")
            .map_err(|e| format!("slot remove result phi failed: {:?}", e))?;
        phi.add_incoming(&[
            (&removed, do_end),
            (&self.container_type().const_zero(), prev_bb),
        ]);
        Ok(Some(phi.as_basic_value()))
    }

    /// Compile an index expression to i64.
    fn slot_index(&mut self, index: &Expr) -> Result<IntValue<'ctx>, String> {
        let value = self.compile_expr(index)?;
        self.cast_value_to_type(value, self.context.i64_type().into())
            .map(|v| v.into_int_value())
    }

    /// Clamp `index` into `[lo, hi]` with selects (no new blocks).
    fn clamp_index(
        &mut self,
        index: IntValue<'ctx>,
        lo: IntValue<'ctx>,
        hi: IntValue<'ctx>,
        name: &str,
    ) -> Result<IntValue<'ctx>, String> {
        let below = self
            .builder
            .build_int_compare(inkwell::IntPredicate::SLT, index, lo, &format!("{}.below", name))
            .map_err(|e| format!("{} below compare failed: {:?}", name, e))?;
        let low = self
            .builder
            .build_select(below, lo, index, &format!("{}.low", name))
            .map_err(|e| format!("{} low select failed: {:?}", name, e))?
            .into_int_value();
        let above = self
            .builder
            .build_int_compare(inkwell::IntPredicate::SGT, low, hi, &format!("{}.above", name))
            .map_err(|e| format!("{} above compare failed: {:?}", name, e))?;
        self.builder
            .build_select(above, hi, low, &format!("{}.clamped", name))
            .map(|v| v.into_int_value())
            .map_err(|e| format!("{} clamp select failed: {:?}", name, e))
    }

    /// Emit `llvm.memcpy` only when `bytes` is non-zero, so a null source for
    /// an empty range is never passed to the intrinsic.
    fn emit_memcpy_guarded(
        &mut self,
        dst: PointerValue<'ctx>,
        src: PointerValue<'ctx>,
        bytes: IntValue<'ctx>,
        name: &str,
    ) -> Result<(), String> {
        self.emit_guarded_copy(dst, src, bytes, name, "llvm.memcpy.p0.p0.i64")
    }

    /// Emit `llvm.memmove` only when `bytes` is non-zero.
    fn emit_memmove_guarded(
        &mut self,
        dst: PointerValue<'ctx>,
        src: PointerValue<'ctx>,
        bytes: IntValue<'ctx>,
        name: &str,
    ) -> Result<(), String> {
        self.emit_guarded_copy(dst, src, bytes, name, "llvm.memmove.p0.p0.i64")
    }

    fn emit_guarded_copy(
        &mut self,
        dst: PointerValue<'ctx>,
        src: PointerValue<'ctx>,
        bytes: IntValue<'ctx>,
        name: &str,
        intrinsic: &str,
    ) -> Result<(), String> {
        let i64_ty = self.context.i64_type();
        let i8_ptr = self.context.ptr_type(inkwell::AddressSpace::default());
        let copy_ty = self.context.void_type().fn_type(
            &[i8_ptr.into(), i8_ptr.into(), i64_ty.into(), self.context.bool_type().into()],
            false,
        );
        let copy_fn = self.module.get_function(intrinsic).unwrap_or_else(|| {
            self.module.add_function(
                intrinsic,
                copy_ty,
                Some(inkwell::module::Linkage::External),
            )
        });
        let copy = |backend: &mut Self| -> Result<(), String> {
            backend
                .builder
                .build_call(
                    copy_fn,
                    &[
                        dst.into(),
                        src.into(),
                        bytes.into(),
                        backend.context.bool_type().const_zero().into(),
                    ],
                    name,
                )
                .map_err(|e| format!("{} failed: {:?}", name, e))?;
            Ok(())
        };
        if let Some(n) = bytes.get_zero_extended_constant() {
            return if n == 0 { Ok(()) } else { copy(self) };
        }
        let parent = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| format!("{} outside a function", name))?;
        let copy_bb = self.context.append_basic_block(parent, &format!("{}.bb", name));
        let cont_bb = self.context.append_basic_block(parent, &format!("{}.cont", name));
        let nonzero = self
            .builder
            .build_int_compare(inkwell::IntPredicate::NE, bytes, i64_ty.const_zero(), name)
            .map_err(|e| format!("{} compare failed: {:?}", name, e))?;
        self.builder
            .build_conditional_branch(nonzero, copy_bb, cont_bb)
            .map_err(|e| format!("{} branch failed: {:?}", name, e))?;
        self.builder.position_at_end(copy_bb);
        copy(self)?;
        self.builder
            .build_unconditional_branch(cont_bb)
            .map_err(|e| format!("{} cont branch failed: {:?}", name, e))?;
        self.builder.position_at_end(cont_bb);
        Ok(())
    }

    /// Lower `unwrap`/`unwrapErr`/`unwrapOr`/`expect`/`expectErr` on a
    /// `Result<T, E>` value `{ i32 tag, ptr payload }`.
    ///
    /// The payload is a stdlib `Result` instance when the value came from the
    /// class factories (`Result::ok`/`err`) and a raw `T`/`E` allocation when
    /// it came from the builtin `Ok`/`Err` constructors. Both share the struct
    /// shape, so the class method is selected at runtime by matching the
    /// payload's vtable; otherwise the payload is decoded as `T`/`E`. A wrong
    /// tag raises the VM's catchable error instead of returning a typed zero.
    fn compile_result_method(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let obj_ty = self.infer_expr_type(obj);
        let params = obj_ty.params();
        let t_ty = params.first().cloned().unwrap_or_else(|| Type::simple("Variant"));
        let e_ty = params.get(1).cloned().unwrap_or_else(|| Type::simple("Variant"));
        let val = self.compile_expr(obj)?;
        let BasicValueEnum::StructValue(sv) = val else {
            return Err(format!(
                "codegen: Result.{} receiver is not a Result struct",
                method
            ));
        };
        let i32_ty = self.context.i32_type();
        let tag = self
            .builder
            .build_extract_value(sv, 0, "result.tag")
            .map_err(|e| format!("result tag extract failed: {:?}", e))?
            .into_int_value();
        let payload = self
            .builder
            .build_extract_value(sv, 1, "result.payload")
            .map_err(|e| format!("result payload extract failed: {:?}", e))?
            .into_pointer_value();
        let is_ok = self
            .builder
            .build_int_compare(inkwell::IntPredicate::EQ, tag, i32_ty.const_zero(), "result.isok")
            .map_err(|e| format!("result isOk compare failed: {:?}", e))?;
        let is_err = self
            .builder
            .build_not(is_ok, "result.iserr")
            .map_err(|e| format!("result isErr failed: {:?}", e))?;

        // Values for the arguments, compiled once and shared by both paths.
        let mut arg_vals: Vec<BasicValueEnum<'ctx>> = Vec::with_capacity(args.len());
        for arg in args {
            arg_vals.push(self.compile_expr(arg)?);
        }

        let raw_ty = match method {
            "unwrapErr" | "expectErr" => &e_ty,
            _ => &t_ty,
        };
        // The payload holds the value as a function return, so interface and
        // container types use the return shape, not the by-ref parameter one.
        let raw_llvm = self
            .sig_ret_llvm_type(Some(raw_ty))?
            .unwrap_or_else(|| i32_ty.into());

        let resolved = self.resolve_mono_class(&obj_ty)?;
        let class_name = self.resolve_class_name(&resolved);
        let vtable = self
            .class_infos
            .get(&class_name)
            .and_then(|info| info.vtable_global);
        let method_fn =
            self.resolve_method_fn_by_arity(&format!("{}_{}", class_name, method), args.len() + 1);
        let (Some(vtable), Some(method_fn)) = (vtable, method_fn) else {
            return self.compile_result_raw_method(
                method,
                is_ok,
                is_err,
                payload,
                raw_llvm,
                &arg_vals,
            );
        };

        let parent = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| "codegen: Result method outside a function".to_string())?;
        let check_bb = self.context.append_basic_block(parent, "result.check");
        let class_bb = self.context.append_basic_block(parent, "result.class");
        let raw_bb = self.context.append_basic_block(parent, "result.raw");
        let merge_bb = self.context.append_basic_block(parent, "result.merge");
        let payload_null = self
            .builder
            .build_is_null(payload, "result.payload.null")
            .map_err(|e| format!("result payload null check failed: {:?}", e))?;
        self.builder
            .build_conditional_branch(payload_null, raw_bb, check_bb)
            .map_err(|e| format!("result payload branch failed: {:?}", e))?;

        self.builder.position_at_end(check_bb);
        let i8_ptr = self.context.ptr_type(inkwell::AddressSpace::default());
        let vt_val = self
            .builder
            .build_load(i8_ptr, payload, "result.vt")
            .map_err(|e| format!("result vtable load failed: {:?}", e))?
            .into_pointer_value();
        // The dynamic specialization can differ from the static one: a call
        // like `Result.ok("a")` with no `E` hint builds `Result<string,
        // Variant>` and is then stored in a `Result<string, string>`. Every
        // Result specialization is still a class-backed payload, so accept
        // them all and dispatch through the payload's own vtable below.
        let mut result_vtables: Vec<_> = self
            .class_infos
            .values()
            .filter(|ci| ci.name == "Result" || ci.name.starts_with("Result__"))
            .filter_map(|ci| ci.vtable_global)
            .collect();
        result_vtables.sort_by_key(|g| g.get_name().to_string_lossy().to_string());
        result_vtables.dedup_by_key(|g| g.get_name().to_string_lossy().to_string());
        let mut is_class = None;
        for vt in &result_vtables {
            let cmp = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    vt_val,
                    vt.as_pointer_value().const_cast(i8_ptr),
                    "result.isclass",
                )
                .map_err(|e| format!("result vtable compare failed: {:?}", e))?;
            is_class = Some(match is_class {
                Some(acc) => self
                    .builder
                    .build_or(acc, cmp, "result.isclass.or")
                    .map_err(|e| format!("result vtable or failed: {:?}", e))?,
                None => cmp,
            });
        }
        let is_class = match is_class {
            Some(v) => v,
            None => self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    vt_val,
                    vtable.as_pointer_value().const_cast(i8_ptr),
                    "result.isclass",
                )
                .map_err(|e| format!("result vtable compare failed: {:?}", e))?,
        };
        self.builder
            .build_conditional_branch(is_class, class_bb, raw_bb)
            .map_err(|e| format!("result class branch failed: {:?}", e))?;

        // Class-backed: call the stdlib method with the payload as `this`.
        // Dispatch through the payload's vtable so the actual specialization's
        // method runs even when it differs from the static type.
        self.builder.position_at_end(class_bb);
        let param_types = method_fn.get_type().get_param_types();
        let mut call_args: Vec<BasicValueEnum<'ctx>> = Vec::new();
        for (i, arg) in arg_vals.iter().enumerate() {
            let pty: Option<BasicTypeEnum<'ctx>> = param_types.get(i + 1).and_then(|pty| {
                match pty {
                    inkwell::types::BasicMetadataTypeEnum::ArrayType(t) => Some((*t).into()),
                    inkwell::types::BasicMetadataTypeEnum::FloatType(t) => Some((*t).into()),
                    inkwell::types::BasicMetadataTypeEnum::IntType(t) => Some((*t).into()),
                    inkwell::types::BasicMetadataTypeEnum::PointerType(t) => Some((*t).into()),
                    inkwell::types::BasicMetadataTypeEnum::StructType(t) => Some((*t).into()),
                    inkwell::types::BasicMetadataTypeEnum::VectorType(t) => Some((*t).into()),
                    _ => None,
                }
            });
            let coerced = match pty {
                Some(pty) => self.cast_value_to_type(*arg, pty)?,
                None => *arg,
            };
            call_args.push(coerced);
        }
        let info = self
            .class_infos
            .get(&class_name)
            .cloned()
            .ok_or_else(|| format!("codegen: Result class '{}' not compiled", class_name))?;
        let called = super::vtable::emit_virtual_call(
            self.context,
            &self.builder,
            &info,
            payload,
            method,
            &call_args,
            Some(raw_llvm),
        )?;
        let called = if called.get_type() == raw_llvm {
            called
        } else {
            self.cast_value_to_type(called, raw_llvm)?
        };
        // Null guards in emit_virtual_call may append blocks; the phi must
        // name the block the builder actually ends in, not class_bb.
        let class_end = self
            .builder
            .get_insert_block()
            .ok_or_else(|| "codegen: Result class path lost its block".to_string())?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("result class merge branch failed: {:?}", e))?;

        // Raw payload: decode T/E, with the tag deciding the branch.
        self.builder.position_at_end(raw_bb);
        let raw = self.compile_result_raw_method(
            method,
            is_ok,
            is_err,
            payload,
            raw_llvm,
            &arg_vals,
        )?;
        let raw_end = self
            .builder
            .get_insert_block()
            .ok_or_else(|| "codegen: Result raw path lost its block".to_string())?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("result raw merge branch failed: {:?}", e))?;

        self.builder.position_at_end(merge_bb);
        let phi = self
            .builder
            .build_phi(called.get_type(), "result.value")
            .map_err(|e| format!("result phi failed: {:?}", e))?;
        phi.add_incoming(&[(&called, class_end), (&raw, raw_end)]);
        Ok(phi.as_basic_value())
    }

    /// Decode the raw `T`/`E` payload of a builtin `Ok`/`Err` Result. The
    /// caller has already positioned the builder at the raw block.
    fn compile_result_raw_method(
        &mut self,
        method: &str,
        is_ok: inkwell::values::IntValue<'ctx>,
        is_err: inkwell::values::IntValue<'ctx>,
        payload: PointerValue<'ctx>,
        raw_llvm: BasicTypeEnum<'ctx>,
        arg_vals: &[BasicValueEnum<'ctx>],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let take_err = matches!(method, "unwrapErr" | "expectErr");
        let condition = if take_err { is_err } else { is_ok };
        let msg = if matches!(method, "expect" | "expectErr") {
            arg_vals.first().copied()
        } else {
            None
        };
        let default = if method == "unwrapOr" {
            Some(match arg_vals.first() {
                Some(v) => self.cast_value_to_type(*v, raw_llvm)?,
                None => raw_llvm.const_zero(),
            })
        } else {
            None
        };

        let parent = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| "codegen: Result raw method outside a function".to_string())?;
        let take_bb = self.context.append_basic_block(parent, "result.take");
        let miss_bb = self.context.append_basic_block(parent, "result.miss");
        let merge_bb = self.context.append_basic_block(parent, "result.raw.merge");
        self.builder
            .build_conditional_branch(condition, take_bb, miss_bb)
            .map_err(|e| format!("result tag branch failed: {:?}", e))?;

        self.builder.position_at_end(take_bb);
        let loaded = self
            .builder
            .build_load(raw_llvm, payload, "result.raw.value")
            .map_err(|e| format!("result raw load failed: {:?}", e))?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("result take merge branch failed: {:?}", e))?;

        self.builder.position_at_end(miss_bb);
        match default {
            Some(default) => {
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(|e| format!("result default merge branch failed: {:?}", e))?;
                self.builder.position_at_end(merge_bb);
                let phi = self
                    .builder
                    .build_phi(raw_llvm, "result.raw.result")
                    .map_err(|e| format!("result raw phi failed: {:?}", e))?;
                phi.add_incoming(&[(&loaded, take_bb), (&default, miss_bb)]);
                Ok(phi.as_basic_value())
            }
            None => {
                let message = match msg {
                    Some(msg) => msg,
                    None => {
                        let text = if take_err {
                            "called unwrapErr on an Ok value"
                        } else {
                            "called unwrap on an Err value"
                        };
                        let constant = self.make_string_global(text);
                        self.string_value_to_basic(constant)?
                    }
                };
                self.emit_throw_string(message)?;
                // The throw ends this block; the merge only takes the value.
                self.builder.position_at_end(merge_bb);
                let phi = self
                    .builder
                    .build_phi(raw_llvm, "result.raw.result")
                    .map_err(|e| format!("result raw phi failed: {:?}", e))?;
                phi.add_incoming(&[(&loaded, take_bb)]);
                Ok(phi.as_basic_value())
            }
        }
    }

    /// Throw a string payload through the shared exception globals, branching
    /// to the enclosing catch block or returning from the function.
    fn emit_throw_string(&mut self, payload: BasicValueEnum<'ctx>) -> Result<(), String> {
        let size = payload
            .get_type()
            .size_of()
            .ok_or_else(|| "codegen: cannot size thrown payload".to_string())?;
        let malloc_fn = self.get_function("titrate_malloc")?;
        let raw = self
            .builder
            .build_call(malloc_fn, &[size.into()], "throw.slot")
            .map_err(|e| format!("throw malloc failed: {:?}", e))?;
        let slot = match raw.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => v.into_pointer_value(),
            _ => return Err("codegen: throw malloc returned no value".to_string()),
        };
        self.builder
            .build_store(slot, payload)
            .map_err(|e| format!("throw payload store failed: {:?}", e))?;
        let exception_global = self.get_exception_global();
        self.builder
            .build_store(exception_global, slot)
            .map_err(|e| format!("throw exception store failed: {:?}", e))?;
        let flag = self.get_exception_flag();
        self.builder
            .build_store(flag, self.context.bool_type().const_all_ones())
            .map_err(|e| format!("throw flag store failed: {:?}", e))?;
        let local_catch = self.catch_stack.last().filter(|ctx| {
            self.builder
                .get_insert_block()
                .and_then(|b| b.get_parent())
                == ctx.catch_block.get_parent()
        });
        if let Some(ctx) = local_catch {
            self.builder
                .build_unconditional_branch(ctx.catch_block)
                .map_err(|e| format!("throw catch branch failed: {:?}", e))?;
        } else {
            self.build_throw_return()?;
        }
        Ok(())
    }

    /// Find a field named `field` whose declared Titrate type is `fn(...)`,
    /// walking the class and its ancestors. The full fn type is returned with
    /// the return type as its last parameter (see `Type::Display`).
    fn fn_field_type(&self, class_name: &str, field: &str) -> Option<Type> {
        let mut current = Some(class_name.to_string());
        let mut visited = std::collections::HashSet::new();
        while let Some(name) = current {
            if !visited.insert(name.clone()) {
                break;
            }
            if let Some(ty) = self.field_titrate_type_names.get(&format!("{}_{}", name, field)) {
                if ty.name() == "fn" {
                    return Some(ty.clone());
                }
            }
            if let Some(ty) = self.class_decls.get(&name).and_then(|cd| {
                cd.members.iter().find_map(|m| match m {
                    ClassMember::Field(f) if f.name == field => Some(f.typ.clone()),
                    _ => None,
                })
            }) {
                return (ty.name() == "fn").then_some(ty);
            }
            current = self
                .class_infos
                .get(&name)
                .and_then(|ci| ci.parent.clone())
                .or_else(|| {
                    self.class_decls
                        .get(&name)
                        .and_then(|cd| cd.parent.as_ref().map(|t| t.name().to_string()))
                });
        }
        None
    }

    /// Dispatch `obj.fnField(args)` through the closure struct held in the
    /// field, rather than treating `fnField` as a virtual method on `obj`.
    /// The field stores `{fn_ptr, capture}` (see `compile_closure`), so the
    /// trampoline is called with `capture` as its hidden first argument.
    fn try_compile_fn_field_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let Expr::MemberAccess(obj, field, _) = callee else {
            return Ok(None);
        };
        let obj_ty = self.infer_expr_type(obj);
        // Generic receivers are compiled under a mangled name. Resolve before
        // any class_infos lookup or field-slot search, as method dispatch does.
        let resolved = self.resolve_mono_class(&obj_ty)?;
        let class_name = self.resolve_class_name(&resolved);
        let Some(mut ty) = self.fn_field_type(&class_name, field) else {
            return Ok(None);
        };
        // The field declaration may still name the class's type parameters
        // (`fn(T, T): int`). Substitute them from the receiver so the indirect
        // call gets the concrete parameter/return types.
        if super::fn_sig_has_type_param(&ty) {
            if let Some((_, decl)) = self.find_generic_class_decl(obj_ty.name()) {
                if decl.type_params.len() == obj_ty.params().len() {
                    let map: std::collections::HashMap<String, Type> = decl
                        .type_params
                        .iter()
                        .map(|tp| tp.name.clone())
                        .zip(obj_ty.params().iter().cloned())
                        .collect();
                    ty = crate::bytecode::compiler::Compiler::substitute_type(&ty, &map);
                }
            }
        }
        // Ordinary methods win over a fn-valued field of the same name.
        if self.class_chain_declares_method(&class_name, field) {
            return Ok(None);
        }
        let Type::Named { params, .. } = ty else {
            return Ok(None);
        };
        if params.is_empty() {
            return Ok(None);
        }
        let (sig_params, ret_part) = params.split_at(params.len() - 1);
        let ret = &ret_part[0];
        // A generic signature has no concrete calling convention; leave such
        // calls to the existing fallbacks (they appear only in uninstantiated
        // default methods).
        if sig_params.iter().any(super::fn_sig_has_type_param)
            || super::fn_sig_has_type_param(ret)
        {
            return Ok(None);
        }
        if args.len() != sig_params.len() {
            return Ok(None);
        }

        // Confirm the receiver's static layout holds a {fn_ptr, capture}
        // closure before emitting any IR. If the field is not a struct here,
        // loading it would leave dead instructions behind on Ok(None).
        let Some(class_info) = self.class_infos.get(&class_name).cloned() else {
            return Ok(None);
        };
        let Some(field_idx) = super::vtable::field_index(&class_info, field) else {
            return Ok(None);
        };
        if !class_info
            .struct_type
            .get_field_types()
            .get(field_idx as usize)
            .is_some_and(|ty| ty.is_struct_type())
        {
            return Ok(None);
        }

        // All structural checks passed; only now emit IR. Resolve the receiver
        // to an object pointer first: an element read from an ArrayList arrives
        // as a {i64, ptr} payload whose field 1 holds the object pointer. The
        // same extraction is used for ordinary method dispatch below.
        let obj_val = self.compile_expr(obj)?;
        let obj_ptr = if obj_val.is_pointer_value() {
            obj_val.into_pointer_value()
        } else if obj_val.is_struct_value() && self.is_string_struct(&obj_val) {
            let raw = self
                .builder
                .build_extract_value(obj_val.into_struct_value(), 1, "fnfield.obj.ptr")
                .map_err(|e| format!("extract fn-field receiver ptr failed: {:?}", e))?;
            if !raw.is_pointer_value() {
                return Ok(None);
            }
            raw.into_pointer_value()
        } else {
            return Ok(None);
        };
        // Use the resolved class (not the receiver's raw inferred name) so the
        // field slot comes from the mangled specialization when applicable.
        let closure =
            emit_field_access(self.context, &self.builder, &class_info, obj_ptr, field)?;
        if !closure.is_struct_value() {
            return Ok(None);
        }
        let sv = closure.into_struct_value();
        let fn_i8 = self
            .builder
            .build_extract_value(sv, 0, "fnfield.fn")
            .map_err(|e| format!("extract fn field fn_ptr failed: {:?}", e))?
            .into_pointer_value();
        let capture = self
            .builder
            .build_extract_value(sv, 1, "fnfield.capture")
            .map_err(|e| format!("extract fn field capture failed: {:?}", e))?
            .into_pointer_value();

        // Build the indirect call with the trampoline signature:
        // fn(i8* capture_data, params...) -> ret (closures.rs:425-429).
        let i8_ptr = self.context.ptr_type(inkwell::AddressSpace::default());
        let mut param_tys: Vec<BasicMetadataTypeEnum<'ctx>> = Vec::new();
        param_tys.push(i8_ptr.into());
        for p in sig_params {
            param_tys.push(self.user_param_llvm_type(p)?.into());
        }
        let ret_ty = self.sig_ret_llvm_type(Some(ret))?;
        let fn_ty = match ret_ty {
            Some(rt) => rt.fn_type(&param_tys, false),
            None => self.context.void_type().fn_type(&param_tys, false),
        };
        let callee_ptr = self
            .builder
            .build_bit_cast(fn_i8, i8_ptr, "fnfield.callee")
            .map_err(|e| format!("bitcast fn field callee failed: {:?}", e))?
            .into_pointer_value();
        let mut call_args: Vec<BasicMetadataValueEnum<'ctx>> = Vec::new();
        call_args.push(capture.into());
        for (i, arg) in args.iter().enumerate() {
            call_args.push(self.coerce_user_call_arg(arg, sig_params.get(i), None)?);
        }
        let call = self
            .builder
            .build_indirect_call(fn_ty, callee_ptr, &call_args, "fnfield.call")
            .map_err(|e| format!("indirect call through fn field failed: {:?}", e))?;
        let result = if ret_ty.is_some() {
            match call.try_as_basic_value() {
                inkwell::values::ValueKind::Basic(v) => v,
                _ => return Err("fn field call did not return a value".to_string()),
            }
        } else {
            self.context.i32_type().const_int(0, false).into()
        };
        Ok(Some(result))
    }

    /// Dispatch `this.method(args)` from an interface default-method body.
    ///
    /// A default body holds `this` as a plain object pointer, so the ordinary
    /// interface-receiver path (which expects a fat pointer) cannot see it.
    /// Wrap the pointer with the interface vtable and dispatch through it.
    fn try_compile_interface_this_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let Expr::MemberAccess(obj, method, _) = callee else {
            return Ok(None);
        };
        if !matches!(obj.as_ref(), Expr::This(_)) {
            return Ok(None);
        }
        let Some(iface) = self.current_class_name.clone() else {
            return Ok(None);
        };
        // Signatures are keyed by interface name only, so a class method body
        // never matches here and keeps its existing direct/virtual dispatch.
        let Some(sig) = self
            .iface_method_sigs
            .get(&(iface.clone(), method.clone()))
            .cloned()
        else {
            return Ok(None);
        };
        let method_names = self
            .interface_decls
            .iter()
            .find(|d| d.name == iface)
            .map(|d| d.methods.iter().map(|m| m.name.clone()).collect::<Vec<_>>())
            .or_else(|| {
                self.interface_infos
                    .get(&iface)
                    .map(|info| info.method_names.clone())
            });
        let Some(method_names) = method_names else {
            return Ok(None);
        };
        let fat = self.wrap_interface_this_ptr(&iface, &method_names)?;
        let mut arg_vals = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            arg_vals.push(Self::meta_to_basic(
                self.coerce_user_call_arg(arg, sig.params.get(i), None)?,
            )?);
        }
        let ret_ty = self.sig_ret_llvm_type(sig.ret.as_ref())?;
        emit_interface_method_call(
            self.context,
            &self.builder,
            build_interface_fat_ptr_type(self.context),
            fat,
            &method_names,
            method,
            &arg_vals,
            ret_ty,
        )
        .map(Some)
    }

    /// Duck-typed call through a `Variant` slot. The VM stores any object in a
    /// Variant parameter and resolves the method on that object, so a method
    /// absent from Variant must never be looked up in Variant's vtable. Match
    /// the object's runtime vtable against classes that declare the method and
    /// dispatch through the matching class; an unmatched object returns a
    /// typed zero, mirroring the VM's null result for a missing method.
    fn try_compile_variant_member_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let Expr::MemberAccess(obj, method, _) = callee else {
            return Ok(None);
        };
        if self.infer_expr_type(obj).name() != "Variant"
            || self.class_chain_declares_method("Variant", method)
        {
            return Ok(None);
        }
        let candidates: Vec<_> = self
            .class_infos
            .iter()
            .filter(|(name, info)| {
                name.as_str() != "Variant"
                    && info.vtable_global.is_some()
                    && info.method_names.iter().any(|m| m == method)
                    && self
                        .method_decl_params(name, method)
                        .is_some_and(|p| p.len() == args.len())
            })
            .map(|(name, info)| (name.clone(), info.clone()))
            .collect();
        if candidates.is_empty() {
            // No compiled class in this program declares the method. The slot's
            // runtime class is unknown here, so return the VM's null-like zero
            // instead of dispatching through Variant's unrelated vtable.
            // shortcut: duck-typed calls cannot reach classes absent from the
            // compilation unit; dispatch improves when such classes are linked.
            for arg in args {
                self.compile_expr(arg)?;
            }
            return Ok(Some(self.context.i32_type().const_zero().into()));
        }

        let obj_val = self.compile_expr(obj)?;
        let BasicValueEnum::StructValue(slot) = obj_val else {
            return Ok(None);
        };
        let tag = self
            .builder
            .build_extract_value(slot, 0, "variant.tag")
            .map_err(|e| format!("variant member tag extract failed: {:?}", e))?
            .into_int_value();
        let payload = self
            .builder
            .build_extract_value(slot, 1, "variant.obj")
            .map_err(|e| format!("variant member receiver extract failed: {:?}", e))?;
        if !payload.is_pointer_value() {
            return Ok(None);
        }
        let obj_ptr = payload.into_pointer_value();
        let i8_ptr = self.context.ptr_type(Default::default());

        let parent = self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_parent())
            .ok_or_else(|| "variant member call outside a function".to_string())?;
        let merge_bb = self.context.append_basic_block(parent, "variant.call.merge");
        let fallback_bb = self.context.append_basic_block(parent, "variant.call.fallback");
        let shape_bb = self.context.append_basic_block(parent, "variant.call.shape");
        let mut next_bb = self.context.append_basic_block(parent, "variant.call.check");
        // Only a zero tag means field 1 is a raw object pointer. Other tags
        // hold numbers or a string payload, whose bytes must not be read as a
        // vtable pointer.
        let is_object = self
            .builder
            .build_int_compare(
                inkwell::IntPredicate::EQ,
                tag,
                tag.get_type().const_zero(),
                "variant.obj.shape",
            )
            .map_err(|e| format!("variant member shape check failed: {:?}", e))?;
        self.builder
            .build_conditional_branch(is_object, shape_bb, fallback_bb)
            .map_err(|e| format!("variant member shape branch failed: {:?}", e))?;
        self.builder.position_at_end(shape_bb);
        let is_null = self
            .builder
            .build_is_null(obj_ptr, "variant.obj.isnull")
            .map_err(|e| format!("variant member null check failed: {:?}", e))?;
        self.builder
            .build_conditional_branch(is_null, fallback_bb, next_bb)
            .map_err(|e| format!("variant member null branch failed: {:?}", e))?;
        self.builder.position_at_end(next_bb);
        let vtable_gep = self
            .builder
            .build_struct_gep(candidates[0].1.struct_type, obj_ptr, 0, "variant.obj.vt.gep")
            .map_err(|e| format!("variant member vtable gep failed: {:?}", e))?;
        let vtable = self
            .builder
            .build_load(i8_ptr, vtable_gep, "variant.obj.vt")
            .map_err(|e| format!("variant member vtable load failed: {:?}", e))?
            .into_pointer_value();

        let declared_ret = candidates
            .iter()
            .find_map(|(name, _)| {
                self.resolve_method_return(name, method)
                    .filter(|t| t.name() != "void")
            })
            .or_else(|| {
                self.iface_method_sigs
                    .iter()
                    .find(|((_, m), _)| m == method)
                    .and_then(|(_, sig)| sig.ret.clone())
            });
        let phi_ty = self
            .sig_ret_llvm_type(declared_ret.as_ref())?
            .unwrap_or_else(|| self.context.i32_type().into());

        let mut incoming = Vec::new();
        for (idx, (class_name, info)) in candidates.iter().enumerate() {
            let match_bb = self.context.append_basic_block(parent, &format!("variant.call.match{}", idx));
            let skip_bb = self.context.append_basic_block(parent, &format!("variant.call.skip{}", idx));
            self.builder.position_at_end(next_bb);
            let expected = info
                .vtable_global
                .expect("candidate vtable checked above")
                .as_pointer_value()
                .const_cast(i8_ptr);
            let same = self
                .builder
                .build_int_compare(inkwell::IntPredicate::EQ, vtable, expected, "variant.vt.eq")
                .map_err(|e| format!("variant member vtable compare failed: {:?}", e))?;
            self.builder
                .build_conditional_branch(same, match_bb, skip_bb)
                .map_err(|e| format!("variant member dispatch branch failed: {:?}", e))?;

            self.builder.position_at_end(match_bb);
            let params = self.method_decl_params(class_name, method);
            let mut arg_vals = Vec::with_capacity(args.len());
            for (i, arg) in args.iter().enumerate() {
                let shaped = self.coerce_user_call_arg(arg, params.as_ref().and_then(|p| p.get(i)), None)?;
                arg_vals.push(Self::meta_to_basic(shaped)?);
            }
            let ret_ty = self
                .resolve_method_return(class_name, method)
                .and_then(|t| self.sig_ret_llvm_type(Some(&t)).ok().flatten());
            let value = emit_virtual_call(
                self.context,
                &self.builder,
                info,
                obj_ptr,
                method,
                &arg_vals,
                ret_ty,
            )?;
            let value = if ret_ty.is_none() {
                // A void candidate (e.g. the iterator's write) has no return
                // value; emit_virtual_call yields an i32 placeholder that
                // cannot be coerced to a sibling candidate's return shape.
                phi_ty.const_zero()
            } else {
                super::vtable::coerce_call_arg(self.context, &self.builder, value, phi_ty)?
            };
            // Null guards in emit_virtual_call may append blocks; the phi must
            // name the block the builder actually ends in, not the entry.
            let pred_bb = self
                .builder
                .get_insert_block()
                .ok_or_else(|| "variant member call lost its insert block".to_string())?;
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(|e| format!("variant member merge branch failed: {:?}", e))?;
            incoming.push((value, pred_bb));
            next_bb = skip_bb;
        }

        let zero = phi_ty.const_zero();
        self.builder.position_at_end(next_bb);
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("variant member no-match branch failed: {:?}", e))?;
        self.builder.position_at_end(fallback_bb);
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("variant member fallback branch failed: {:?}", e))?;
        incoming.push((zero, next_bb));
        incoming.push((zero, fallback_bb));

        self.builder.position_at_end(merge_bb);
        let phi = self
            .builder
            .build_phi(phi_ty, "variant.call.result")
            .map_err(|e| format!("variant member phi failed: {:?}", e))?;
        let refs: Vec<_> = incoming.iter().map(|(v, b)| (v as &dyn BasicValue, *b)).collect();
        phi.add_incoming(&refs);
        Ok(Some(phi.as_basic_value()))
    }

    /// Numeric Variant values are carried as `{ i64 bits, ptr tag }` slots
    /// from `ArrayList<Variant>` elements. Field 1 is a tag cell, not a
    /// pointer to a Variant instance, so the ordinary member dispatch would
    /// read it as a receiver and fault. Read the scalar from field 0 instead.
    fn try_compile_variant_payload_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let Expr::MemberAccess(obj, method, _) = callee else {
            return Ok(None);
        };
        // A cast expression `x as Variant` infers the source type, not the
        // target, so recognise the explicit cast too: its lowered value is the
        // same two-word slot.
        let is_variant = self.resolve_class_name(self.infer_expr_type(obj).name()) == "Variant"
            || matches!(obj.as_ref(), Expr::Cast(_, t, _) if t.name() == "Variant");
        if !is_variant || !args.is_empty() {
            return Ok(None);
        }
        let mut obj_val = self.compile_expr(obj)?;
        if !obj_val.is_struct_value() {
            // `literal as Variant` lowers to the bare scalar; box it into the
            // two-word Variant slot so the payload words below are meaningful.
            let slot_ty = super::types::llvm_type(self.context, &Type::simple("Variant"))?;
            obj_val = self.cast_value_to_type(obj_val, slot_ty)?;
        }
        if !obj_val.is_struct_value() || !self.is_string_struct(&obj_val) {
            return Ok(None);
        }
        // `Variant.toString()` on a raw scalar/string slot must render that
        // payload; dispatching it through the Variant vtable reads the payload
        // word as an object pointer and faults. A real stdlib `Variant`
        // instance shares the same slot shape (instance in field 1), so pick
        // the class method at runtime when the vtable matches.
        if method.as_str() == "toString" {
            let class_fn = self
                .class_infos
                .get("Variant")
                .and_then(|info| info.vtable_global)
                .and_then(|_| self.module.get_function("Variant_toString"));
            let Some(class_fn) = class_fn else {
                let sv = self.basic_to_string_value(obj_val)?;
                return self.string_value_to_basic(sv).map(Some);
            };
            let sv = obj_val.into_struct_value();
            let len_bits = self
                .builder
                .build_extract_value(sv, 0, "variant.tostring.len")
                .map_err(|e| format!("variant toString len extract failed: {:?}", e))?
                .into_int_value();
            let payload = self
                .builder
                .build_extract_value(sv, 1, "variant.tostring.obj")
                .map_err(|e| format!("variant toString payload extract failed: {:?}", e))?
                .into_pointer_value();
            let current = self
                .builder
                .get_insert_block()
                .ok_or_else(|| "codegen: Variant.toString outside a function".to_string())?;
            let handle_bb = self.context.insert_basic_block_after(current, "variant.tostring.handle");
            let entry_bb = self.context.insert_basic_block_after(handle_bb, "variant.tostring.entry");
            let vt_bb = self.context.insert_basic_block_after(entry_bb, "variant.tostring.vt");
            let class_bb = self.context.insert_basic_block_after(vt_bb, "variant.tostring.class");
            let payload_bb = self.context.insert_basic_block_after(class_bb, "variant.tostring.payload");
            let merge_bb = self.context.insert_basic_block_after(payload_bb, "variant.tostring.merge");
            // A runtime handle id (>= 2^62) in the length word is a class
            // instance registered by the native runtime, not an object
            // pointer: dereferencing it as a vtable would fault.
            let i64_ty = self.context.i64_type();
            let is_handle = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::SGE,
                    len_bits,
                    i64_ty.const_int(Self::HANDLE_ID_BASE as u64, false),
                    "variant.tostring.is_handle",
                )
                .map_err(|e| format!("variant toString handle cmp failed: {:?}", e))?;
            self.builder
                .build_conditional_branch(is_handle, handle_bb, entry_bb)
                .map_err(|e| format!("variant toString handle branch failed: {:?}", e))?;
            self.builder.position_at_end(handle_bb);
            let type_tag = self
                .builder
                .build_ptr_to_int(payload, i64_ty, "variant.tostring.type_tag")
                .map_err(|e| format!("variant toString type tag failed: {:?}", e))?;
            let handle_tv = self.build_handle_titrate_value(len_bits, type_tag)?;
            let handle_result = native_bridge::emit_native_call_tv(
                self.context,
                &self.builder,
                &self.module,
                "toString",
                &[handle_tv],
            )?;
            let handle_str = native_bridge::unmarshal_from_titrate_declared(
                self.context,
                &self.builder,
                handle_result,
                &Type::simple("string"),
                Some(&Type::simple("string")),
            )?;
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(|e| format!("variant toString handle branch to merge failed: {:?}", e))?;
            let handle_end = self
                .builder
                .get_insert_block()
                .ok_or_else(|| "codegen: Variant.toString handle block lost".to_string())?;
            self.builder.position_at_end(entry_bb);
            // A numeric shape word (int/long marker, float width code, or a
            // legacy null with a payload) is not an object pointer: reading a
            // vtable through it would fault.
            let (is_marker, width_code) = self.variant_shape_words(payload)?;
            let is_null = self
                .builder
                .build_is_null(payload, "variant.tostring.null")
                .map_err(|e| format!("variant toString null check failed: {:?}", e))?;
            let has_code = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::NE,
                    width_code,
                    i64_ty.const_zero(),
                    "variant.tostring.width",
                )
                .map_err(|e| format!("variant toString width cmp failed: {:?}", e))?;
            let numeric = self
                .builder
                .build_or(is_null, is_marker, "variant.tostring.numeric")
                .map_err(|e| format!("variant toString numeric or failed: {:?}", e))?;
            let numeric = self
                .builder
                .build_or(numeric, has_code, "variant.tostring.numeric2")
                .map_err(|e| format!("variant toString numeric or2 failed: {:?}", e))?;
            self.builder
                .build_conditional_branch(numeric, payload_bb, vt_bb)
                .map_err(|e| format!("variant toString branch failed: {:?}", e))?;
            self.builder.position_at_end(vt_bb);
            let i8_ptr = self.context.ptr_type(Default::default());
            let vt_val = self
                .builder
                .build_load(i8_ptr, payload, "variant.tostring.vt")
                .map_err(|e| format!("variant toString vtable load failed: {:?}", e))?
                .into_pointer_value();
            let expected = self
                .class_infos
                .get("Variant")
                .and_then(|info| info.vtable_global)
                .map(|g| g.as_pointer_value().const_cast(i8_ptr))
                .ok_or_else(|| "codegen: Variant vtable missing".to_string())?;
            let is_class = self
                .builder
                .build_int_compare(inkwell::IntPredicate::EQ, vt_val, expected, "variant.tostring.isclass")
                .map_err(|e| format!("variant toString vtable compare failed: {:?}", e))?;
            self.builder
                .build_conditional_branch(is_class, class_bb, payload_bb)
                .map_err(|e| format!("variant toString class branch failed: {:?}", e))?;
            self.builder.position_at_end(payload_bb);
            let rendered = self.basic_to_string_value(BasicValueEnum::StructValue(sv))?;
            let rendered = self.string_value_to_basic(rendered)?;
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(|e| format!("variant toString payload branch failed: {:?}", e))?;
            let payload_end = self
                .builder
                .get_insert_block()
                .ok_or_else(|| "codegen: Variant.toString payload block lost".to_string())?;
            self.builder.position_at_end(class_bb);
            let called = self
                .builder
                .build_call(class_fn, &[payload.into()], "variant.tostring.class")
                .map_err(|e| format!("variant toString class call failed: {:?}", e))?
                .try_as_basic_value()
                .unwrap_basic();
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(|e| format!("variant toString class branch failed: {:?}", e))?;
            let class_end = self
                .builder
                .get_insert_block()
                .ok_or_else(|| "codegen: Variant.toString class block lost".to_string())?;
            self.builder.position_at_end(merge_bb);
            let phi = self
                .builder
                .build_phi(super::types::string_type(self.context), "variant.tostring.result")
                .map_err(|e| format!("variant toString phi failed: {:?}", e))?;
            phi.add_incoming(&[
                (&handle_str, handle_end),
                (&rendered, payload_end),
                (&called, class_end),
            ]);
            return Ok(Some(phi.as_basic_value()));
        }
        if !matches!(method.as_str(), "asInt" | "asLong" | "asFloat" | "asDouble") {
            return Ok(None);
        }
        // A raw boxed scalar keeps its bits in field 0 and has no object in
        // field 1; a real stdlib `Variant` instance shares the slot shape with
        // its instance in field 1. Like `toString` above, pick the class method
        // at runtime when the vtable matches, otherwise read the numeric word.
        let sv = obj_val.into_struct_value();
        let bits = self
            .builder
            .build_extract_value(sv, 0, "variant.num")
            .map_err(|e| format!("variant payload extract failed: {:?}", e))?
            .into_int_value();
        let payload = self
            .builder
            .build_extract_value(sv, 1, "variant.num.obj")
            .map_err(|e| format!("variant numeric payload extract failed: {:?}", e))?
            .into_pointer_value();
        let target: BasicTypeEnum<'ctx> = match method.as_str() {
            "asInt" => self.context.i32_type().into(),
            "asLong" => self.context.i64_type().into(),
            "asFloat" => self.context.f32_type().into(),
            _ => self.context.f64_type().into(),
        };
        let i64_ty = self.context.i64_type();
        let (is_marker, width_code) = self.variant_shape_words(payload)?;
        let has_code = self
            .builder
            .build_int_compare(
                inkwell::IntPredicate::NE,
                width_code,
                i64_ty.const_zero(),
                "variant.num.width",
            )
            .map_err(|e| format!("variant num width cmp failed: {:?}", e))?;
        let numeric = if target.is_float_type() {
            // Unbox through the struct when a float width code is present so a
            // boxed double keeps its value; the raw bits are an integer.
            let from_box =
                self.cast_value_to_type(BasicValueEnum::StructValue(sv), target)?;
            let from_int = self.cast_value_to_type(bits.into(), target)?;
            self.builder
                .build_select(has_code, from_box, from_int, "variant.num.float")
                .map_err(|e| format!("variant num float select failed: {:?}", e))?
        } else {
            self.cast_value_to_type(bits.into(), target)?
        };
        let class_fn = self.module.get_function(&format!("Variant_{}", method));
        let vtable = self
            .class_infos
            .get("Variant")
            .and_then(|info| info.vtable_global);
        let (Some(class_fn), Some(vtable)) = (class_fn, vtable) else {
            return Ok(Some(numeric));
        };
        let current = self
            .builder
            .get_insert_block()
            .ok_or_else(|| "codegen: Variant numeric call outside a function".to_string())?;
        let check_bb = self.context.insert_basic_block_after(current, "variant.num.check");
        let class_bb = self.context.insert_basic_block_after(check_bb, "variant.num.class");
        let merge_bb = self.context.insert_basic_block_after(class_bb, "variant.num.merge");
        let is_null = self
            .builder
            .build_is_null(payload, "variant.num.null")
            .map_err(|e| format!("variant numeric null check failed: {:?}", e))?;
        let numeric_shape = self
            .builder
            .build_or(is_null, is_marker, "variant.num.numeric")
            .map_err(|e| format!("variant num numeric or failed: {:?}", e))?;
        let numeric_shape = self
            .builder
            .build_or(numeric_shape, has_code, "variant.num.numeric2")
            .map_err(|e| format!("variant num numeric or2 failed: {:?}", e))?;
        self.builder
            .build_conditional_branch(numeric_shape, merge_bb, check_bb)
            .map_err(|e| format!("variant numeric branch failed: {:?}", e))?;
        self.builder.position_at_end(check_bb);
        let i8_ptr = self.context.ptr_type(inkwell::AddressSpace::default());
        let vt_val = self
            .builder
            .build_load(i8_ptr, payload, "variant.num.vt")
            .map_err(|e| format!("variant numeric vtable load failed: {:?}", e))?
            .into_pointer_value();
        let expected = vtable.as_pointer_value().const_cast(i8_ptr);
        let is_class = self
            .builder
            .build_int_compare(inkwell::IntPredicate::EQ, vt_val, expected, "variant.num.isclass")
            .map_err(|e| format!("variant numeric vtable compare failed: {:?}", e))?;
        self.builder
            .build_conditional_branch(is_class, class_bb, merge_bb)
            .map_err(|e| format!("variant numeric class branch failed: {:?}", e))?;
        self.builder.position_at_end(class_bb);
        let called = self
            .builder
            .build_call(class_fn, &[payload.into()], "variant.num.class")
            .map_err(|e| format!("variant numeric class call failed: {:?}", e))?
            .try_as_basic_value()
            .unwrap_basic();
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("variant numeric class branch to merge failed: {:?}", e))?;
        self.builder.position_at_end(merge_bb);
        let phi = self
            .builder
            .build_phi(target, "variant.num.result")
            .map_err(|e| format!("variant numeric phi failed: {:?}", e))?;
        phi.add_incoming(&[(&numeric, current), (&numeric, check_bb), (&called, class_bb)]);
        Ok(Some(phi.as_basic_value()))
    }

    pub(super) fn compile_call_member(&mut self, callee: &Expr, args: &[Expr]) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        self.compile_call_member_with_type_args(callee, args, &[])
    }

    pub(super) fn compile_call_member_with_type_args(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        explicit_type_args: &[Type],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        if let Expr::Identifier(name, _) = callee {
            if name == "Sys_args" && args.is_empty() {
                return self.compile_sys_args().map(Some);
            }
        }

        // `map.put(key, container)`: a map stores containers by value, so the
        // entry would go stale once the source slot is mutated (the VM shares
        // the reference). Capture the key once into a stable slot, dispatch
        // normally, then remember the alias so a later mutation writes the
        // updated header back into the map.
        if let Expr::MemberAccess(obj, method, _) = callee {
            if method == "put"
                && args.len() == 2
                && !self.suppress_container_alias
                && Self::is_shared_container_ty(&self.infer_expr_type(&args[1]))
                && self.container_slot_key(obj).is_some()
                && self.container_slot_key(&args[1]).is_some()
                && !matches!(&args[0], Expr::Identifier(n, _) if n.starts_with("__trc_alias_key_"))
            {
                let key_ty = self.infer_expr_type(&args[0]);
                let key_val = self.compile_expr(&args[0])?;
                let key_name = format!("__trc_alias_key_{}", self.string_counter);
                self.string_counter += 1;
                let key_slot = self
                    .build_entry_alloca(key_val.get_type(), &key_name)
                    .map_err(|e| format!("alias key alloca failed: {:?}", e))?;
                self.builder
                    .build_store(key_slot, key_val)
                    .map_err(|e| format!("alias key store failed: {:?}", e))?;
                self.locals.insert(
                    key_name.clone(),
                    LocalVar {
                        ptr: key_slot,
                        ty: key_val.get_type(),
                        titrate_type: Some(key_ty.name().to_string()),
                        full_type: Some(key_ty.clone()),
                        shared: false,
                        closure_sig: None,
                    },
                );
                let mut new_args = args.to_vec();
                new_args[0] = Expr::Identifier(key_name.clone(), crate::ast::Span::unknown());
                let previous = self.suppress_container_alias;
                self.suppress_container_alias = true;
                let result =
                    self.compile_call_member_with_type_args(callee, &new_args, explicit_type_args);
                self.suppress_container_alias = previous;
                self.locals.remove(&key_name);
                let result = result?;
                if let Some(map) = self.container_slot_key(obj) {
                    if self.alias_slot_ptr(&map)?.is_some() {
                        self.invalidate_map_aliases(obj, Some((key_val, &key_ty)), Some(&args[1]));
                        self.record_container_alias(obj, key_val, &key_ty, &args[1])?;
                    }
                }
                return Ok(result);
            }
        }

        // `list.add(container)` / `list.set(i, container)`: the element slot
        // holds a by-value copy of the header too, so remember the index and
        // refresh it when the source slot is mutated later.
        if let Expr::MemberAccess(obj, method, _) = callee {
            if !self.suppress_container_alias
                && matches!(method.as_str(), "add" | "set")
                && !args.is_empty()
                && Self::is_shared_container_ty(
                    &self.infer_expr_type(args.last().expect("non-empty checked")),
                )
                && self.container_slot_key(obj).is_some()
                && self.container_slot_key(args.last().expect("non-empty checked")).is_some()
            {
                let value_expr = args.last().expect("non-empty checked").clone();
                if method == "set" || args.len() == 2 {
                    let index_ty = self.infer_expr_type(&args[0]);
                    let index_val = self.compile_expr(&args[0])?;
                    let index_name = format!("__trc_alias_idx_{}", self.string_counter);
                    self.string_counter += 1;
                    let index_slot = self
                        .build_entry_alloca(index_val.get_type(), &index_name)
                        .map_err(|e| format!("alias index alloca failed: {:?}", e))?;
                    self.builder
                        .build_store(index_slot, index_val)
                        .map_err(|e| format!("alias index store failed: {:?}", e))?;
                    self.locals.insert(
                        index_name.clone(),
                        LocalVar {
                            ptr: index_slot,
                            ty: index_val.get_type(),
                            titrate_type: Some(index_ty.name().to_string()),
                            full_type: Some(index_ty),
                            shared: false,
                            closure_sig: None,
                        },
                    );
                    let mut new_args = args.to_vec();
                    new_args[0] =
                        Expr::Identifier(index_name.clone(), crate::ast::Span::unknown());
                    let previous = self.suppress_container_alias;
                    self.suppress_container_alias = true;
                    let result = self.compile_call_member_with_type_args(
                        callee,
                        &new_args,
                        explicit_type_args,
                    );
                    self.suppress_container_alias = previous;
                    self.locals.remove(&index_name);
                    let result = result?;
                    self.note_container_list_mutation(obj);
                    self.record_container_list_alias(
                        obj,
                        index_slot,
                        index_val.get_type(),
                        &value_expr,
                    )?;
                    return Ok(result);
                }
                // `add(value)`: the new element sits at size - 1.
                let previous = self.suppress_container_alias;
                self.suppress_container_alias = true;
                let result =
                    self.compile_call_member_with_type_args(callee, args, explicit_type_args);
                self.suppress_container_alias = previous;
                let result = result?;
                if let Some(list_key) = self.container_slot_key(obj) {
                    if let Some(list_ptr) = self.alias_slot_ptr(&list_key)? {
                        let list_val = self
                            .builder
                            .build_load(self.container_type(), list_ptr, "alias.list.val")
                            .map_err(|e| format!("alias list load failed: {:?}", e))?;
                        let list_ty = self.infer_expr_type(obj);
                        let size = self.compile_native_call_declared(
                            "ArrayList_size",
                            &[list_val],
                            std::slice::from_ref(&list_ty),
                            None,
                        )?;
                        let size = self
                            .cast_value_to_type(size, self.context.i64_type().into())?
                            .into_int_value();
                        let index = self
                            .builder
                            .build_int_sub(
                                size,
                                self.context.i64_type().const_int(1, false),
                                "alias.list.idx",
                            )
                            .map_err(|e| format!("alias list index failed: {:?}", e))?;
                        let index_slot = self
                            .build_entry_alloca(self.context.i64_type().into(), "alias.list.idx.slot")
                            .map_err(|e| format!("alias list index alloca failed: {:?}", e))?;
                        self.builder
                            .build_store(index_slot, index)
                            .map_err(|e| format!("alias list index store failed: {:?}", e))?;
                        self.record_container_list_alias(
                            obj,
                            index_slot,
                            self.context.i64_type().into(),
                            &value_expr,
                        )?;
                    }
                }
                return Ok(result);
            }
            // Index-shifting mutations invalidate element aliases.
            if matches!(
                method.as_str(),
                "set" | "remove" | "removeAt" | "pop" | "clear" | "addAll" | "removeAll"
                    | "retainAll"
            ) {
                self.note_container_list_mutation(obj);
            }
        }

        // `this.method()` inside an interface default body: `this` is a raw
        // object pointer, so dispatch it through an interface fat pointer.
        if let Some(v) = self.try_compile_interface_this_call(callee, args)? {
            return Ok(Some(v));
        }

        // A Variant slot may hold a boxed scalar rather than a Variant object.
        if let Some(v) = self.try_compile_variant_payload_call(callee, args)? {
            return Ok(Some(v));
        }

        // A function-valued field is a closure struct, not a vtable method.
        // Try it only when the name is not a real method on the receiver's
        // class, so ordinary method dispatch is never shadowed. Native and
        // container fallbacks still run afterward for non-field calls.
        if let Some(v) = self.try_compile_fn_field_call(callee, args)? {
            return Ok(Some(v));
        }

        // Builtin containers have no dedicated native for `.clone()` or the
        // single-argument `.update(other)` merge. Lower them through the
        // container buffer / HashMap_put native before the generic
        // TypeName_methodName dispatch, which cannot resolve those names.
        if let Expr::MemberAccess(obj, method, _) = callee {
            let obj_ty = self.infer_expr_type(obj);
            let type_name = obj_ty.name();
            if matches!(type_name, "ArrayList" | "array" | "HashMap") {
                if method == "clone" && args.is_empty() {
                    return self.compile_container_clone(obj).map(Some);
                }
                // No `ArrayList_toArray` native exists in LLVM; the VM's
                // native returns a shallow copy, which is exactly `clone`.
                if matches!(type_name, "ArrayList" | "array")
                    && method == "toArray"
                    && args.is_empty()
                {
                    return self.compile_container_clone(obj).map(Some);
                }
                if matches!(type_name, "ArrayList" | "array") {
                    let int_index = args.len() == 1
                        && matches!(
                            self.infer_expr_type(&args[0]).name(),
                            "int" | "long" | "u32" | "u64" | "size" | "byte" | "short" | "u8" | "u16"
                        );
                    if (method == "remove" && int_index) || method == "pop" {
                        // Two-word elements must be removed in place: the
                        // native bridge rebuilds every element from its tag,
                        // which loses nested-container and Variant payloads.
                        if let Some(result) =
                            self.try_compile_arraylist_slot_store(obj, method, args)?
                        {
                            return Ok(Some(result));
                        }
                        return self
                            .compile_arraylist_wrapper_method(obj, method, args)
                            .map(Some);
                    }
                    // A non-index remove reaches the `.tr` overload in the VM;
                    // lower it on the native handle (`this` is an object, not a
                    // container, so leave direct self-calls alone).
                    if method == "remove"
                        && args.len() == 1
                        && !Self::vm_native_handles_container_method("ArrayList", method, int_index)
                        && !matches!(obj.as_ref(), Expr::This(_))
                    {
                        return self
                            .compile_arraylist_remove_element(obj, &args[0])
                            .map(Some);
                    }
                    if method == "addAll" {
                        return self
                            .compile_arraylist_wrapper_method(obj, method, args)
                            .map(Some);
                    }
                    if (matches!(method.as_str(), "lastIndexOf" | "map" | "filter" | "forEach")
                        && args.len() == 1)
                        || (method == "slice" && args.len() == 3)
                    {
                        return self
                            .compile_arraylist_wrapper_method(obj, method, args)
                            .map(Some);
                    }
                }
                // VM fallthrough wrapper methods with no matching native:
                // lower them on the native handle instead of the class vtable.
                // `this` inside a wrapper method is an object, not a container.
                if type_name == "HashMap"
                    && matches!(
                        method.as_str(),
                        "compute" | "computeIfPresent" | "remove"
                    )
                    && !args.is_empty()
                    && !matches!(obj.as_ref(), Expr::This(_))
                {
                    return self.compile_hashmap_wrapper_method(obj, method, args).map(Some);
                }
                if type_name == "HashMap" && method == "update" {
                    if args.len() == 2 {
                        let map_val = self.compile_expr(obj)?;
                        let key_val = self.compile_expr(&args[0])?;
                        let val_val = self.compile_expr(&args[1])?;
                        let key_ty = self.infer_expr_type(&args[0]);
                        let val_ty = self.infer_expr_type(&args[1]);
                        let result = self.compile_native_call_declared(
                            "HashMap_put",
                            &[map_val, key_val, val_val],
                            &[obj_ty.clone(), key_ty, val_ty],
                            Some(&obj_ty),
                        )?;
                        self.store_back_member_container(obj, result)?;
                        return Ok(Some(result));
                    }
                    if args.len() == 1 {
                        let result = self.compile_hashmap_update(obj, &args[0])?;
                        self.store_back_member_container(obj, result)?;
                        return Ok(Some(result));
                    }
                }
            }
        }

        // Result<T, E> payload accessors: the payload is a stdlib Result
        // instance for class-built values and a raw T/E for Ok()/Err().
        if let Expr::MemberAccess(obj, method, _) = callee {
            if self.infer_expr_type(obj).name() == "Result"
                && matches!(method.as_str(), "unwrap" | "unwrapErr" | "unwrapOr" | "expect" | "expectErr")
            {
                return self.compile_result_method(obj, method, args).map(Some);
            }
        }

        // Result<T, E> methods on a returned Result value: isOk()/isErr().
        if let Expr::MemberAccess(obj, method, _) = callee {
            if self.infer_expr_type(obj).name() == "Result"
                && (method == "isOk" || method == "isErr")
            {
                let val = self.compile_expr(obj)?;
                if let BasicValueEnum::StructValue(sv) = val {
                    let tag = self.builder.build_extract_value(sv, 0, "result.tag")
                        .map_err(|e| format!("result tag extract failed: {:?}", e))?
                        .into_int_value();
                    let ok = self.builder.build_int_compare(
                        inkwell::IntPredicate::EQ,
                        tag,
                        self.context.i32_type().const_zero(),
                        "result.isok",
                    ).map_err(|e| format!("result isOk compare failed: {:?}", e))?;
                    let ret = if method == "isOk" { ok } else {
                        self.builder.build_not(ok, "result.iserr")
                            .map_err(|e| format!("result isErr failed: {:?}", e))?
                    };
                    return Ok(Some(ret.into()));
                }
            }
        }

        // Primitive receiver method call: `x.toString()`. The generic prefix
        // trial below would bind `double.toString()` to `ArrayList_toString`
        // (same native name shape) and pass a double where a container is
        // expected. Marshal directly through the `toString` native instead.
        if let Expr::MemberAccess(obj, method, _) = callee {
            let obj_ty = self.infer_expr_type(obj);
            if method == "toString"
                && matches!(obj_ty.name(),
                    "int" | "double" | "float" | "long" | "bool" | "char"
                    | "byte" | "short" | "half" | "quad" | "vast" | "uvast")
            {
                let val = self.compile_expr(obj)?;
                let is_int_ty = val.is_int_value()
                    && val.into_int_value().get_type().get_bit_width() > 1;
                let normal = self.compile_native_call_declared(
                    "toString",
                    &[val],
                    &[obj_ty],
                    Some(&Type::simple("string")),
                )?;
                // An integer sentinel from a missing HashMap.get prints as
                // "null". Only for a direct map lookup: the signed minimum is
                // also a legal value (Integer.toString(MIN_VALUE) prints it).
                let from_map_lookup = matches!(&**obj, Expr::Call(c, _, _, _)
                    if matches!(&**c, Expr::MemberAccess(_, m, _) if m == "get" || m == "getOrDefault"));
                if is_int_ty && from_map_lookup {
                    let iv = val.into_int_value();
                    let is_null = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::EQ,
                            iv,
                            Self::null_int_sentinel(iv.get_type()),
                            "to_string.isnull",
                        )
                        .map_err(|e| format!("toString null cmp failed: {:?}", e))?;
                    let null_sv = self.make_string_global("null");
                    let null_str = self.string_value_to_basic(null_sv)?;
                    let result = self
                        .builder
                        .build_select(is_null, null_str, normal, "to_string.value")
                        .map_err(|e| format!("toString null select failed: {:?}", e))?;
                    return Ok(Some(result));
                }
                return Ok(Some(normal));
            }
        }

        // Native function call: Math.sin(x), String.length(s), parseInt(s), etc.
        // This is a fallback after user-defined functions have been checked.
        // But first check for container method calls (obj.method(args)) which need
        // special dispatch to compile_array_get_string, compile_array_length, etc.
        if let Expr::MemberAccess(obj, method, _) = callee {
            if let Expr::Identifier(name, _) = obj.as_ref() {
                if self.locals.contains_key(name.as_str()) {
                    if let Some(titrate_type) = self
                        .locals
                        .get(name.as_str())
                        .and_then(|v| v.titrate_type.as_ref())
                    {
                        if *titrate_type == "ArrayList" {
                            if method == "get" && args.len() == 1 {
                                return (self.compile_array_get_string(obj, &args[0])).map(Some);
                            }
                            if method == "size" && args.is_empty() {
                                return (self.compile_array_length(obj)).map(Some);
                            }
                            if method == "sort" && args.is_empty() {
                                return (self.compile_array_sort(obj)).map(Some);
                            }
                        }
                    }
                }
            }
        }

        if let Some(native_name) = native_bridge::try_native_call_name(callee) {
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
            // A missing HashMap.get carries the integer null sentinel; render
            // it as "null" just like the VM's dynamically typed toString does.
            // Only for a direct map lookup: the signed minimum is a legal
            // value too.
            let from_map_lookup = args.first().is_some_and(|a| matches!(a, Expr::Call(c, _, _, _)
                if matches!(&**c, Expr::MemberAccess(_, m, _) if m == "get" || m == "getOrDefault")));
            if native_name == "Integer_toString"
                && from_map_lookup
                && arg_vals.len() == 1
                && arg_vals[0].is_int_value()
                && arg_vals[0].into_int_value().get_type().get_bit_width() > 1
            {
                let iv = arg_vals[0].into_int_value();
                let is_null = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        iv,
                        Self::null_int_sentinel(iv.get_type()),
                        "to_string.isnull",
                    )
                    .map_err(|e| format!("toString null cmp failed: {:?}", e))?;
                let null_sv = self.make_string_global("null");
                let null_str = self.string_value_to_basic(null_sv)?;
                let result = self
                    .builder
                    .build_select(is_null, null_str, result, "to_string.value")
                    .map_err(|e| format!("toString null select failed: {:?}", e))?;
                return Ok(Some(result));
            }
            return Ok(Some(result));
        }

        // Container method call: args.size(), parts.get(i), etc.
        // Resolve the type of the object to find the correct native function name.
        if let Expr::MemberAccess(obj, method, _) = callee {
            // For Sys_args().size() or String.split(x, y).size() style calls.
            // Check if the obj is a Call or StaticCall returning a known container type.
            let obj_type_name: Option<String> = match obj.as_ref() {
                Expr::Call(inner_callee, _, _, _) => native_bridge::try_native_call_name(inner_callee)
                    .map(|n| {
                        native_bridge::infer_native_return_type(&n)
                            .name()
                            .to_string()
                    }),
                Expr::StaticCall {
                    class_name,
                    method: inner_method,
                    ..
                } => {
                    let native_name = format!("{}_{}", class_name, inner_method);
                    if native_bridge::is_native_function(&native_name) {
                        Some(
                            native_bridge::infer_native_return_type(&native_name)
                                .name()
                                .to_string(),
                        )
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(ref type_name_str) = obj_type_name {
                let native_prefix: &str = match type_name_str.as_str() {
                    "ArrayList" | "array" => "ArrayList",
                    "HashMap" => "HashMap",
                    "string" => "String",
                    other => other,
                };
                // Method name aliases: Titrate method names that differ from native function names.
                let mut resolved_method = match (native_prefix, method.as_str()) {
                    ("HashMap", "hasKey") => "containsKey".to_string(),
                    ("Regex", "matches") => "match".to_string(),
                    _ => method.clone(),
                };
                // ArrayList.remove(int) removes by index; the native
                // `ArrayList_remove` removes by value. Use removeAt instead.
                if native_prefix == "ArrayList" && method == "remove" && args.len() == 1
                    && matches!(self.infer_expr_type(&args[0]).name(),
                        "int" | "long" | "u32" | "u64" | "size" | "byte" | "short" | "u8" | "u16")
                {
                    resolved_method = "removeAt".to_string();
                }
                if native_prefix == "ArrayList" && method == "add" && args.len() == 2
                    && matches!(self.infer_expr_type(&args[0]).name(),
                        "int" | "long" | "u32" | "u64" | "size" | "byte" | "short" | "u8" | "u16")
                {
                    return self.compile_arraylist_insert(obj, &args[0], &args[1]).map(Some);
                }
                let full_native = format!("{}_{}", native_prefix, resolved_method);
                // Special handling for ArrayList.get — use type-aware compile_array_get_string.
                if native_prefix == "ArrayList" && method == "get" && args.len() == 1 {
                    return (self.compile_array_get_string(obj, &args[0])).map(Some);
                }
                // Special handling for ArrayList.size — use compile_array_length.
                if native_prefix == "ArrayList" && method == "size" && args.is_empty() {
                    return (self.compile_array_length(obj)).map(Some);
                }
                // No ArrayList_subList native exists; lower the slice inline.
                if native_prefix == "ArrayList" && method == "subList" && args.len() == 2 {
                    return self.compile_sublist(obj, &args[0], &args[1]).map(Some);
                }
                if native_bridge::is_native_function(&full_native)
                    && self.module.get_function(&full_native).is_none()
                {
                    let obj_ty = self.infer_expr_type(obj);
                    let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                    let mut arg_types: Vec<Type> = Vec::new();
                    for arg in args {
                        let arg_ty = self.infer_expr_type(arg);
                        let val = self.compile_expr(arg)?;
                        arg_vals.push(val);
                        arg_types.push(arg_ty);
                    }
                    // Load the receiver after the arguments: an argument may
                    // grow this same container, leaving an earlier header
                    // pointing at the old backing buffer.
                    let obj_val = self.compile_expr(obj)?;
                    arg_vals.insert(0, obj_val);
                    arg_types.insert(0, obj_ty);
                    return (self.compile_native_call_declared(
                        &full_native,
                        &arg_vals,
                        &arg_types,
                        None,
                    )).map(Some);
                }
            }
            // Collect all Identifier / MemberAccess objects to try
            let titrate_type_name: Option<String> = match obj.as_ref() {
                Expr::Identifier(name, _) => self
                    .locals
                    .get(name.as_str())
                    .and_then(|v| v.titrate_type.as_deref())
                    .map(|s| s.to_string())
                    .or_else(|| {
                        self.globals
                            .get(name.as_str())
                            .map(|g| g.titrate_ty.name().to_string())
                    }),
                Expr::MemberAccess(_, _, _) => {
                    // The receiver is a field access (e.g. `this.x`): use the
                    // field's type, not the enclosing object's class name.
                    let ty = self.infer_expr_type(obj);
                    Some(ty.name().to_string())
                }
                Expr::Call(_, _, _, _) => {
                    // Call infer_expr_type on the Call itself (not its callee),
                    // so that e.g. g.get(a).put(b,d) correctly resolves via
                    // the Expr::Call branch which handles MemberAccess callees.
                    let ty = self.infer_expr_type(obj);
                    Some(ty.name().to_string())
                }
                _ => None,
            };
            if let Some(ref type_name) = titrate_type_name {
                let native_prefix: &str = match type_name.as_str() {
                    "ArrayList" | "array" => "ArrayList",
                    "HashMap" => "HashMap",
                    "string" => "String",
                    other => other,
                };
                // Method name aliases: Titrate method names that differ from native function names.
                let mut resolved_method = match (native_prefix, method.as_str()) {
                    ("HashMap", "hasKey") => "containsKey".to_string(),
                    ("Regex", "matches") => "match".to_string(),
                    _ => method.clone(),
                };
                let remove_arg_is_index = native_prefix == "ArrayList"
                    && method == "remove"
                    && args.len() == 1
                    && Self::is_index_type(&self.infer_expr_type(&args[0]));
                if remove_arg_is_index {
                    resolved_method = "removeAt".to_string();
                }
                if native_prefix == "ArrayList" {
                    if let Some(result) = self.try_compile_arraylist_slot_store(obj, method, args)? {
                        return Ok(Some(result));
                    }
                }
                if native_prefix == "ArrayList" && method == "add" && args.len() == 2
                    && matches!(self.infer_expr_type(&args[0]).name(),
                        "int" | "long" | "u32" | "u64" | "size" | "byte" | "short" | "u8" | "u16")
                {
                    return self.compile_arraylist_insert(obj, &args[0], &args[1]).map(Some);
                }
                let native_name = format!("{}_{}", native_prefix, resolved_method);
                // Element-type-aware ArrayList.get / ArrayList.size for any
                // ArrayList-typed receiver (locals, `this.field`, `obj.field`).
                // The generic native bridge returns a `{i64, ptr}` string struct
                // for every `ArrayList_get` result, which corrupts numeric
                // elements (the codegen then reinterprets the payload bits).
                if native_prefix == "ArrayList" && method == "get" && args.len() == 1 {
                    return (self.compile_array_get_string(obj, &args[0])).map(Some);
                }
                if native_prefix == "HashMap" && method == "get" && args.len() == 1 {
                    if let Some(value_ty) = self.infer_expr_type(obj).params().get(1).cloned() {
                        if matches!(value_ty.name(),
                            "int" | "double" | "float" | "long" | "bool" | "byte"
                            | "short" | "half" | "quad" | "u8" | "u16" | "u32" | "u64" | "size"
                            | "string" | "Variant")
                            || self.class_infos.contains_key(value_ty.name())
                        {
                            return self.compile_hashmap_get_typed(obj, &args[0], &value_ty).map(Some);
                        }
                    }
                }
                if native_prefix == "ArrayList" && method == "size" && args.is_empty() {
                    return (self.compile_array_length(obj)).map(Some);
                }
                if native_prefix == "ArrayList" && method == "subList" && args.len() == 2 {
                    return self.compile_sublist(obj, &args[0], &args[1]).map(Some);
                }
                // `iterator()` has no native: build the real ArrayListIterator
                // so hasNext/next dispatch through its methods. Only a pure
                // receiver is re-compiled inside the synthesized `new`.
                if native_prefix == "ArrayList" && method == "iterator" && args.is_empty() {
                    if let Some(elem) = self.array_element_type(obj) {
                        if self.pure_slot_ptr(obj)?.is_some() {
                            let it_ty = Type::generic("ArrayListIterator", vec![elem]);
                            let new_expr = Expr::New(
                                it_ty.clone(),
                                vec![obj.as_ref().clone()],
                                crate::ast::Span::unknown(),
                            );
                            let obj_val = self.compile_expr(&new_expr)?;
                            // `iterator()` is declared to return the `Iterator`
                            // interface, so hand back a fat pointer. A raw class
                            // pointer leaks out otherwise, and a later wrap at a
                            // call site only sees the bare generic base name
                            // (its type arguments are gone), finds no vtable and
                            // returns a null fat pointer that crashes on use.
                            if obj_val.is_pointer_value()
                                && self.interface_infos.contains_key("Iterator")
                            {
                                let class_name = self
                                    .mono_mangled_for(&it_ty)
                                    .unwrap_or_else(|| it_ty.name().to_string());
                                return self
                                    .wrap_object_ptr_in_interface(
                                        obj_val.into_pointer_value(),
                                        "Iterator",
                                        &class_name,
                                    )
                                    .map(Some);
                            }
                            return Ok(Some(obj_val));
                        }
                    }
                }
                // A builtin container's wrapper method (lib/tt/util/HashMap.tr)
                // forwards to `this.map`, a field that only exists on a real
                // wrapper object. A native-map handle cast to HashMap has no
                // such field, so prefer the native container method when one
                // exists, even if the wrapper symbol was compiled.
                let builtin_container =
                    matches!(type_name.as_str(), "ArrayList" | "array" | "HashMap");
                if native_bridge::is_native_function(&native_name)
                    && !self.class_declares_method(type_name, method)
                    && (builtin_container || self.module.get_function(&native_name).is_none())
                {
                    let obj_ty = self.infer_expr_type(obj);
                    let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                    let mut arg_types: Vec<Type> = Vec::new();
                    for arg in args {
                        let arg_ty = self.infer_expr_type(arg);
                        let mut val = self.compile_expr(arg)?;
                        // A container element slot only keeps the object word:
                        // store an interface value as its object pointer, not
                        // the `{ obj, vtable }` fat pointer, so the native
                        // bridge does not tag it as a string and drop it. The
                        // vtable is rebuilt from the object when read back.
                        if self.is_interface_ty(&arg_ty) && val.is_struct_value() {
                            if let BasicValueEnum::StructValue(sv) = val {
                                if sv.get_type().count_fields() == 2 {
                                    if let Ok(first) = self.builder.build_extract_value(sv, 0, "iface.arg.obj") {
                                        if first.is_pointer_value() {
                                            val = first;
                                        }
                                    }
                                }
                            }
                        }
                        arg_vals.push(val);
                        arg_types.push(arg_ty);
                    }
                    // Load the receiver after the arguments: an argument may
                    // grow this same container, leaving an earlier header
                    // pointing at the old backing buffer.
                    let obj_val = self.compile_expr(obj)?;
                    arg_vals.insert(0, obj_val);
                    arg_types.insert(0, obj_ty);
                    let mutator = Self::is_container_mutator(&native_name);
                    let wrapper_ret = self.resolve_method_return(type_name, method);
                    // Do not shape the result by the wrapper's declared type: it
                    // may still name an unresolved type parameter (`V`), which
                    // unmarshals as an opaque pointer and truncates a real
                    // string payload. The native name table knows the shape.
                    let result = self.compile_native_call_declared(
                        &native_name,
                        &arg_vals,
                        &arg_types,
                        None,
                    )?;
                    if mutator {
                        self.store_back_member_container(obj, result)?;
                        // A void wrapper method still evaluates to the native
                        // mutator's result in the VM (a container value is
                        // truthy). The native slot `{ 0, data }` of an emptied
                        // map would read as false through a bool cast, so keep
                        // the VM's truthy expression value instead.
                        if wrapper_ret.as_ref().is_some_and(|t| t.name() == "void") {
                            return Ok(Some(self.context.i32_type().const_int(1, false).into()));
                        }
                    }
                    // A map stores containers by value, so a container local
                    // copied into it would go stale on the next mutation.
                    // Record the alias (plain put) or drop stale ones (any
                    // other map mutation).
                    self.after_container_mutation(
                        &native_name,
                        obj,
                        args,
                        &arg_vals,
                        &arg_types,
                    )?;
                    return Ok(Some(result));
                }
            }
        }

        // Duck-typed call on a dynamic Variant slot: the VM resolves the
        // method on the object actually stored in the slot. Try real classes
        // before falling through to Variant's own (unrelated) vtable.
        if let Some(v) = self.try_compile_variant_member_call(callee, args)? {
            return Ok(Some(v));
        }

        // Method call on a class instance: obj.method(args)
        if let Expr::MemberAccess(obj, method, _) = callee {
            let obj_val = self.compile_expr(obj)?;
            // Check if this is an interface fat pointer (struct value).
            if obj_val.is_struct_value() {
                // Look up the interface info from the object's type.
                let obj_type = self.infer_expr_type(obj);
                let iface_name = obj_type.name();
                if let Some(iface_info) = self.interface_infos.get(iface_name).cloned() {
                    // `toString` is inherited from Object, not declared by
                    // the interface, so it has no vtable slot. The VM resolves
                    // it on the runtime class; dispatch among the compiled
                    // implementers by their class vtable and fall back to the
                    // polymorphic native when none matches.
                    if method == "toString"
                        && !iface_info.method_names.iter().any(|m| m == "toString")
                    {
                        let obj_ptr = self
                            .builder
                            .build_extract_value(obj_val.into_struct_value(), 0, "tostring.obj")
                            .map_err(|e| format!("extract toString object failed: {:?}", e))?
                            .into_pointer_value();
                        let candidate_names: Vec<String> = self
                            .interface_vtables
                            .keys()
                            .filter(|(i, _)| i == iface_name)
                            .map(|(_, c)| c.clone())
                            .collect();
                        let candidates: Vec<(String, super::vtable::ClassInfo<'ctx>)> =
                            candidate_names
                                .into_iter()
                                .filter_map(|c| {
                                    self.class_infos.get(&c).cloned().map(|ci| (c, ci))
                                })
                                .filter(|(c, ci)| {
                                    ci.vtable_global.is_some()
                                        && ci.method_names.iter().any(|m| m == "toString")
                                        && self
                                            .module
                                            .get_function(&format!("{}_toString", c))
                                            .is_some()
                                })
                                .collect();
                        if candidates.is_empty() {
                            return self
                                .compile_native_call_declared(
                                    "toString",
                                    &[obj_ptr.into()],
                                    std::slice::from_ref(&obj_type),
                                    Some(&Type::simple("string")),
                                )
                                .map(Some);
                        }
                        let i8_ptr = self.context.ptr_type(Default::default());
                        let string_ty = super::types::string_type(self.context);
                        let current = self
                            .builder
                            .get_insert_block()
                            .ok_or_else(|| "codegen: interface toString outside a function".to_string())?;
                        let merge_bb = self.context.insert_basic_block_after(current, "iface.tostring.merge");
                        let fallback_bb =
                            self.context.insert_basic_block_after(merge_bb, "iface.tostring.fallback");
                        let mut next_bb =
                            self.context.insert_basic_block_after(fallback_bb, "iface.tostring.check");
                        // Enter the dispatch chain from the current block.
                        self.builder
                            .build_unconditional_branch(next_bb)
                            .map_err(|e| format!("interface toString dispatch branch failed: {:?}", e))?;
                        let mut incoming: Vec<(BasicValueEnum<'ctx>, inkwell::basic_block::BasicBlock<'ctx>)> =
                            Vec::new();
                        // The object's class vtable is stable across checks; load
                        // it once in the first check block so it dominates all.
                        self.builder.position_at_end(next_bb);
                        let class_vt = self
                            .builder
                            .build_load(i8_ptr, obj_ptr, "iface.tostring.vt")
                            .map_err(|e| format!("interface toString vtable load failed: {:?}", e))?
                            .into_pointer_value();
                        for (idx, (_, ci)) in candidates.iter().enumerate() {
                            let expected = ci
                                .vtable_global
                                .expect("candidate vtable checked above")
                                .as_pointer_value()
                                .const_cast(i8_ptr);
                            let match_bb = self
                                .context
                                .insert_basic_block_after(next_bb, &format!("iface.tostring.match{}", idx));
                            let skip_bb = self
                                .context
                                .insert_basic_block_after(match_bb, &format!("iface.tostring.skip{}", idx));
                            self.builder.position_at_end(next_bb);
                            let same = self
                                .builder
                                .build_int_compare(
                                    inkwell::IntPredicate::EQ,
                                    class_vt,
                                    expected,
                                    "iface.tostring.eq",
                                )
                                .map_err(|e| format!("interface toString vtable compare failed: {:?}", e))?;
                            self.builder
                                .build_conditional_branch(same, match_bb, skip_bb)
                                .map_err(|e| format!("interface toString branch failed: {:?}", e))?;
                            self.builder.position_at_end(match_bb);
                            // Direct call: the class vtable already matched, so
                            // the concrete toString is known. Routing through
                            // emit_virtual_call would add guard blocks that
                            // interleave badly with this dispatch chain.
                            let to_string_fn = self
                                .module
                                .get_function(&format!("{}_toString", ci.name))
                                .ok_or_else(|| format!("codegen: '{}' toString missing", ci.name))?;
                            let call = self
                                .builder
                                .build_call(to_string_fn, &[obj_ptr.into()], "iface.tostring.call")
                                .map_err(|e| format!("interface toString call failed: {:?}", e))?;
                            let value = match call.try_as_basic_value() {
                                inkwell::values::ValueKind::Basic(v) => v,
                                _ => string_ty.const_zero(),
                            };
                            let value = super::vtable::coerce_call_arg(
                                self.context,
                                &self.builder,
                                value,
                                string_ty,
                            )?;
                            self.builder
                                .build_unconditional_branch(merge_bb)
                                .map_err(|e| format!("interface toString match branch failed: {:?}", e))?;
                            let pred = self
                                .builder
                                .get_insert_block()
                                .ok_or_else(|| "codegen: interface toString match block lost".to_string())?;
                            incoming.push((value, pred));
                            next_bb = skip_bb;
                        }
                        self.builder.position_at_end(next_bb);
                        self.builder
                            .build_unconditional_branch(fallback_bb)
                            .map_err(|e| format!("interface toString fallback branch failed: {:?}", e))?;
                        self.builder.position_at_end(fallback_bb);
                        let native = self.compile_native_call_declared(
                            "toString",
                            &[obj_ptr.into()],
                            std::slice::from_ref(&obj_type),
                            Some(&Type::simple("string")),
                        )?;
                        let native = self.cast_value_to_type(native, string_ty)?;
                        self.builder
                            .build_unconditional_branch(merge_bb)
                            .map_err(|e| format!("interface toString native branch failed: {:?}", e))?;
                        let pred = self
                            .builder
                            .get_insert_block()
                            .ok_or_else(|| "codegen: interface toString native block lost".to_string())?;
                        incoming.push((native, pred));
                        self.builder.position_at_end(merge_bb);
                        let phi = self
                            .builder
                            .build_phi(string_ty, "iface.tostring.result")
                            .map_err(|e| format!("interface toString phi failed: {:?}", e))?;
                        let refs: Vec<_> =
                            incoming.iter().map(|(v, b)| (v as &dyn BasicValue, *b)).collect();
                        phi.add_incoming(&refs);
                        return Ok(Some(phi.as_basic_value()));
                    }
                    // Shape args and the return type by the declared interface
                    // signature so the indirect call matches every
                    // implementation (container slots, nested fat pointers).
                    let mut sig = self
                        .iface_method_sigs
                        .get(&(iface_name.to_string(), method.clone()))
                        .cloned()
                        .unwrap_or(IfaceMethodSig {
                            params: Vec::new(),
                            ret: None,
                        });
                    // The vtable is shared across every instantiation, so the
                    // stored signature still names the interface's type
                    // parameters. Substitute them from the receiver type
                    // (`Iterator<int>.next()` returns int, not an opaque ptr).
                    if let Some(decl) = self
                        .interface_decls
                        .iter()
                        .find(|d| d.name == iface_name)
                        .cloned()
                    {
                        if !decl.type_params.is_empty() {
                            use crate::bytecode::compiler::Compiler as BcCompiler;
                            let map: std::collections::HashMap<String, Type> = decl
                                .type_params
                                .iter()
                                .map(|tp| tp.name.clone())
                                .zip(obj_type.params().iter().cloned())
                                .collect();
                            if !map.is_empty() {
                                sig.params = sig
                                    .params
                                    .iter()
                                    .map(|t| BcCompiler::substitute_type(t, &map))
                                    .collect();
                                sig.ret =
                                    sig.ret.as_ref().map(|t| BcCompiler::substitute_type(t, &map));
                            }
                        }
                    }
                    // A value typed as an interface arrives either as a real
                    // fat pointer or as a container slot `{ i64, ptr }` whose
                    // first word is the object pointer (the vtable word is not
                    // preserved across the native container bridge). Extract
                    // the object word so the vtable can be rebuilt from it.
                    let obj_and_vt = match obj_val {
                        BasicValueEnum::StructValue(sv) => {
                            let fat = if sv.get_type() == iface_info.fat_ptr_type {
                                sv
                            } else {
                                reshape_container_or_fat_ptr(
                                    &self.builder,
                                    sv,
                                    iface_info.fat_ptr_type,
                                )?
                            };
                            let first = self
                                .builder
                                .build_extract_value(fat, 0, "iface.obj.ptr")
                                .map_err(|e| format!("extract iface object failed: {:?}", e))?;
                            let second = self
                                .builder
                                .build_extract_value(fat, 1, "iface.vt.ptr")
                                .map_err(|e| format!("extract iface vtable failed: {:?}", e))?;
                            match (first, second) {
                                (
                                    BasicValueEnum::PointerValue(p),
                                    BasicValueEnum::PointerValue(vt),
                                ) => Some((p, vt)),
                                _ => None,
                            }
                        }
                        BasicValueEnum::PointerValue(p) => {
                            Some((p, self.context.ptr_type(Default::default()).const_null()))
                        }
                        _ => None,
                    };
                    let obj_ptr = obj_and_vt.map(|(p, _)| p);
                    // A class held as an interface may expose methods the
                    // interface itself does not declare (`insert` on an
                    // insert-iterator typed as `Iterator`). Dispatch those on
                    // the object's real class vtable instead of the interface
                    // slot table, which has no entry for them.
                    if let Some(obj_ptr) = obj_ptr {
                        if !iface_info.method_names.iter().any(|m| m == method) {
                            return self
                                .dispatch_extra_interface_method(
                                    obj_ptr,
                                    method,
                                    args,
                                    sig.ret.as_ref(),
                                )
                                .map(Some);
                        }
                    }
                    let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                    for (i, arg) in args.iter().enumerate() {
                        arg_vals.push(Self::meta_to_basic(
                            self.coerce_user_call_arg(arg, sig.params.get(i), None)?,
                        )?);
                    }
                    let ret_ty = self.sig_ret_llvm_type(sig.ret.as_ref())?;
                    let call_fat = match obj_and_vt {
                        Some((obj_ptr, orig_vt)) => {
                            self.reconstruct_interface_fat_ptr(obj_ptr, iface_name, orig_vt)?
                        }
                        None => obj_val,
                    };
                    return (emit_interface_method_call(
                        self.context,
                        &self.builder,
                        iface_info.fat_ptr_type,
                        call_fat,
                        &iface_info.method_names,
                        method,
                        &arg_vals,
                        ret_ty,
                    )).map(Some);
                }
                // Route container .get() and .size() to typed implementations
                // when the object is an ArrayList (struct value {i64, ptr}).
                if let Expr::Identifier(name, _) = &**obj {
                    if let Some(local) = self.locals.get(name) {
                        if let Some(ref titrate_type) = local.titrate_type {
                            if titrate_type == "ArrayList" || titrate_type == "array" {
                                if method == "get" && args.len() == 1 {
                                    return (self.compile_array_get_string(obj, &args[0])).map(Some);
                                }
                                if method == "size" && args.is_empty() {
                                    return (self.compile_array_length(obj)).map(Some);
                                }
                                // For other methods, fall through to native bridge
                            }
                        }
                    }
                }
            }
            let obj_ptr_opt = if obj_val.is_pointer_value() {
                Some(obj_val.into_pointer_value())
            } else if obj_val.is_struct_value() && self.is_string_struct(&obj_val) {
                // A class element read from a generic ArrayList arrives as a
                // {i64, ptr} struct; field 1 holds the object pointer.
                if let BasicValueEnum::StructValue(sv) = obj_val {
                    self.builder.build_extract_value(sv, 1, "obj.ptr").ok()
                        .and_then(|v| if v.is_pointer_value() { Some(v.into_pointer_value()) } else { None })
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(obj_ptr) = obj_ptr_opt {
                // A null receiver must raise a catchable error like the VM,
                // not dereference address zero. A class-name receiver
                // (`A.f()`, the static-style call) is deliberately a null
                // `this`, so it must not take the error path. An uppercase
                // identifier that names no local or global is a module or
                // class reference too (`String.compareTo`), and the static
                // dispatcher below handles it; guarding it here aborts the
                // whole program before that dispatch is reached.
                let static_receiver = matches!(obj.as_ref(), Expr::Identifier(n, _)
                    if self.class_infos.contains_key(n.as_str())
                        || self.class_decls.contains_key(n.as_str())
                        || (n.starts_with(|c: char| c.is_uppercase())
                            && !self.locals.contains_key(n.as_str())
                            && self.global_key(n.as_str()).is_none()));
                if !static_receiver {
                    self.guard_null_receiver(obj_ptr, method)?;
                }
                // Look up the class name from the object's type,
                // instantiating generic receivers on demand.
                let obj_type = self.infer_expr_type(obj);
                let resolved = self.resolve_mono_class(&obj_type)?;
                // A source name may be module-qualified (`Codecvt.CodecvtUtf8`)
                // while declarations are registered under the bare class name.
                let bare = self.resolve_class_name(&resolved);
                let class_name = bare.as_str();
                if let Some(class_info) = self.class_infos.get(class_name).cloned() {
                    // A factory may have built a different specialization than
                    // the one the receiver is declared as; dispatch by the
                    // object's runtime vtable when that is possible.
                    if let Some(v) = self.try_dispatch_generic_runtime(
                        obj_ptr,
                        class_name,
                        method,
                        args,
                        explicit_type_args,
                    )? {
                        return Ok(Some(v));
                    }
                    // Statically dispatch only when no subclass overrides
                    // the method; a subclass instance in this variable must
                    // reach its override through dynamic dispatch.
                    let overridden = self.class_infos.values().any(|info| {
                        info.name != class_name
                            && info.method_names.iter().any(|m| m == method)
                            && self.is_subclass_of(&info.name, class_name)
                    });
                    // A method signature may retain type parameters that the
                    // class specialization could not resolve (e.g. `U` in
                    // `Optional<int>.map`). Deduce them from this call's
                    // arguments and dispatch to a concrete specialization.
                    let names = self.unresolved_method_type_params(class_name, method);
                    if !names.is_empty() {
                        if let Some(formals) = self.method_decl_params(class_name, method) {
                            let mut bound = std::collections::HashMap::new();
                            let explicit = explicit_type_args.len() == names.len();
                            let mut complete = explicit || formals.len() == args.len();
                            if explicit {
                                for (n, t) in names.iter().zip(explicit_type_args.iter()) {
                                    bound.insert(n.clone(), t.clone());
                                }
                            } else {
                                for (formal, arg) in formals.iter().zip(args.iter()) {
                                    // A closure literal's inferred type is the
                                    // bare `fn`, losing its parameter and
                                    // return types; rebuild the full signature
                                    // so a generic method (`thenApply<R>`)
                                    // can bind R from `fn(int): string`.
                                    let actual = match arg {
                                        Expr::Closure {
                                            params, return_type, ..
                                        } => Type::Named {
                                            name: "fn".to_string(),
                                            params: params
                                                .iter()
                                                .map(|(_, t)| t.clone())
                                                .chain(std::iter::once(return_type.clone()))
                                                .collect(),
                                        },
                                        _ => self.infer_expr_type(arg),
                                    };
                                    complete &= Self::unify_type_arg(formal, &actual, &names, &mut bound);
                                }
                            }
                            let deduced: Option<Vec<Type>> =
                                names.iter().map(|n| bound.get(n).cloned()).collect();
                            if complete {
                                if let Some(bound) = deduced {
                                    if let Some((specialized, params)) = self.instantiate_llvm_method(
                                        class_name, method, &names, &bound,
                                    )? {
                                        let arg_vals = self.build_method_call_args(
                                            specialized,
                                            Some(&params),
                                            args,
                                        )?;
                                        return emit_direct_call(
                                            self.context,
                                            &self.builder,
                                            specialized,
                                            obj_ptr,
                                            &arg_vals,
                                        ).map(Some);
                                    }
                                }
                            }
                        }
                    }
                    // First try direct method call (look up the method function by name).
                    let method_fn_name = format!("{}_{}", class_name, method);
                    if !overridden {
                        let arg_types: Vec<Type> =
                            args.iter().map(|a| self.infer_expr_type(a)).collect();
                        if let Some((method_fn, method_params)) =
                            self.resolve_method_overload(class_name, method, &arg_types)
                        {
                            let arg_vals = self.build_method_call_args(
                                method_fn,
                                Some(&method_params),
                                args,
                            )?;
                            return (emit_direct_call(
                                self.context,
                                &self.builder,
                                method_fn,
                                obj_ptr,
                                &arg_vals,
                            )).map(Some);
                        }
                        let method_fn =
                            self.resolve_method_fn_by_arity(&method_fn_name, args.len() + 1);
                        if let Some(method_fn) = method_fn {
                            let method_params = self.method_decl_params(class_name, method);
                            let arg_vals = self.build_method_call_args(
                                method_fn,
                                method_params.as_deref(),
                                args,
                            )?;
                            return (emit_direct_call(
                                self.context,
                                &self.builder,
                                method_fn,
                                obj_ptr,
                                &arg_vals,
                            )).map(Some);
                        }
                        // Inherited method: no override exists below this
                        // class, so the nearest ancestor implementation is
                        // the correct target. Walk the parent chain (child
                        // structs embed parent fields first, so `this`
                        // passes through unchanged).
                        let mut ancestor = class_info.parent.clone();
                        let mut seen = std::collections::HashSet::new();
                        while let Some(pname) = ancestor {
                            if !seen.insert(pname.clone()) {
                                break;
                            }
                            let cand = format!("{}_{}", pname, method);
                            let mf = self.resolve_method_fn_by_arity(&cand, args.len() + 1);
                            if let Some(mf) = mf {
                                let mp = self.method_decl_params(&pname, method);
                                let arg_vals = self.build_method_call_args(
                                    mf,
                                    mp.as_deref(),
                                    args,
                                )?;
                                return (emit_direct_call(
                                    self.context,
                                    &self.builder,
                                    mf,
                                    obj_ptr,
                                    &arg_vals,
                                )).map(Some);
                            }
                            ancestor = self
                                .class_infos
                                .get(&pname)
                                .and_then(|i| i.parent.clone());
                        }
                    }
                    // Fall back to virtual call. Declared parameter types shape
                    // the args (container slots, fat pointers) like the
                    // overrides expect; the indirect type follows the args.
                    let method_params = self.method_decl_params(class_name, method);
                    let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                    for (i, arg) in args.iter().enumerate() {
                        match method_params.as_ref().and_then(|p| p.get(i)) {
                            Some(ty) => arg_vals.push(Self::meta_to_basic(
                                self.coerce_user_call_arg(arg, Some(ty), None)?,
                            )?),
                            None => {
                                if Self::is_shared_container_ty(&self.infer_expr_type(arg)) {
                                    arg_vals.push(self.container_slot_ptr(arg)?.into());
                                } else {
                                    arg_vals.push(self.compile_expr(arg)?);
                                }
                            }
                        }
                    }
                    let ret_ty = self
                        .resolve_method_return(class_name, method)
                        .and_then(|t| self.sig_ret_llvm_type(Some(&t)).ok().flatten());
                    return (emit_virtual_call(
                        self.context,
                        &self.builder,
                        &class_info,
                        obj_ptr,
                        method,
                        &arg_vals,
                        ret_ty,
                    )).map(Some);
                }
                // Fallback: look up the method function directly by convention
                // ClassName_methodName, even without class_infos. Several
                // modules may declare a class with the same name, so the bare
                // symbol can be a different overload: bind by arity.
                let method_fn_name = format!("{}_{}", class_name, method);
                if let Some(method_fn) = self.resolve_user_fn(&method_fn_name, args.len() + 1) {
                    let method_params = self.method_decl_params(class_name, method);
                    let arg_vals = self.build_method_call_args(
                        method_fn,
                        method_params.as_deref(),
                        args,
                    )?;
                    return (emit_direct_call(
                        self.context,
                        &self.builder,
                        method_fn,
                        obj_ptr,
                        &arg_vals,
                    )).map(Some);
                }
                // Try generic container methods: ArrayList_get, HashMap_get, etc.
                if let Some(method_fn) = self.module.get_function(&format!("ArrayList_{}", method))
                {
                    let arg_vals = self.build_method_call_args(method_fn, None, args)?;
                    return (emit_direct_call(
                        self.context,
                        &self.builder,
                        method_fn,
                        obj_ptr,
                        &arg_vals,
                    )).map(Some);
                }
                if let Some(method_fn) = self.module.get_function(&format!("HashMap_{}", method)) {
                    let arg_vals = self.build_method_call_args(method_fn, None, args)?;
                    return (emit_direct_call(
                        self.context,
                        &self.builder,
                        method_fn,
                        obj_ptr,
                        &arg_vals,
                    )).map(Some);
                }
            }
        }

        // General native fallback for MemberAccess calls that weren't caught above.
        // Tries TypeName_methodName as a native function for any object type.
        if let Expr::MemberAccess(obj, method, _) = callee {
            let obj_ty = self.infer_expr_type(obj);
            let type_name = obj_ty.name();
            // HashMap stdlib wrapper methods without a native shim.
            if type_name == "HashMap"
                && matches!(
                    method.as_str(),
                    "getOrDefault" | "putIfAbsent" | "replace" | "pop" | "computeIfAbsent" | "merge"
                )
            {
                return self
                    .compile_hashmap_wrapper_method(obj, method, args)
                    .map(Some);
            }
            let native_prefix: &str = match type_name {
                "ArrayList" | "array" => "ArrayList",
                "HashMap" => "HashMap",
                "string" => "String",
                other => other,
            };
            let native_name = format!("{}_{}", native_prefix, method);
            // Element-type-aware ArrayList.get / ArrayList.size for any
            // ArrayList-typed receiver. The generic native bridge returns a
            // `{i64, ptr}` string struct for every `ArrayList_get` result,
            // which corrupts numeric elements (the codegen then reinterprets
            // the payload bits as a string).
            if native_prefix == "ArrayList" && method == "get" && args.len() == 1 {
                return (self.compile_array_get_string(obj, &args[0])).map(Some);
            }
            if native_prefix == "ArrayList" && method == "size" && args.is_empty() {
                return (self.compile_array_length(obj)).map(Some);
            }
            if native_prefix == "ArrayList" && method == "sort" && args.is_empty() {
                return (self.compile_array_sort(obj)).map(Some);
            }
            if native_bridge::is_native_function(&native_name)
                && !self.class_declares_method(type_name, method)
            {
                let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                let mut arg_types: Vec<Type> = Vec::new();
                let obj_val = self.compile_expr(obj)?;
                let obj_t = self.infer_expr_type(obj);
                arg_vals.push(obj_val);
                arg_types.push(obj_t);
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
                // Container mutators return (the updated container).map(Some); store it back
                // into the receiver so mutations persist across the value-copy
                // native bridge (e.g. `this.xs.add(v)` updates the field).
                if Self::is_container_mutator(&native_name) {
                    self.store_back_member_container(obj, result)?;
                }
                self.after_container_mutation(
                    &native_name,
                    obj,
                    args,
                    &arg_vals,
                    &arg_types,
                )?;
                return Ok(Some(result));
            }
            // Last resort: compile obj as pointer and try ClassName_methodName as direct LLVM function.
            if let Ok(obj_val) = self.compile_expr(obj) {
                if obj_val.is_pointer_value() {
                    let obj_ptr = obj_val.into_pointer_value();
                    let direct_fn_name = format!("{}_{}", type_name, method);
                    if let Some(method_fn) = self.resolve_user_fn(&direct_fn_name, args.len() + 1) {
                        let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                        for arg in args {
                            arg_vals.push(self.compile_expr(arg)?);
                        }
                        return (emit_direct_call(
                            self.context,
                            &self.builder,
                            method_fn,
                            obj_ptr,
                            &arg_vals,
                        )).map(Some);
                    }
                    // Try ArrayList_/HashMap_ as direct functions for generic containers.
                    if let Some(method_fn) =
                        self.module.get_function(&format!("ArrayList_{}", method))
                    {
                        let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                        for arg in args {
                            arg_vals.push(self.compile_expr(arg)?);
                        }
                        return (emit_direct_call(
                            self.context,
                            &self.builder,
                            method_fn,
                            obj_ptr,
                            &arg_vals,
                        )).map(Some);
                    }
                    if let Some(method_fn) =
                        self.module.get_function(&format!("HashMap_{}", method))
                    {
                        let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                        for arg in args {
                            arg_vals.push(self.compile_expr(arg)?);
                        }
                        return (emit_direct_call(
                            self.context,
                            &self.builder,
                            method_fn,
                            obj_ptr,
                            &arg_vals,
                        )).map(Some);
                    }
                }
            }
        }

        // Container fallback: for chained calls like g.get(a).put(b,d) or
        // Static-style calls through a class name (`Char.toString(x)`) are not
        // value receivers: route them to the static dispatcher. The prefix
        // trial below would otherwise hijack them (e.g. Char.toString
        // resolving to ArrayList_toString with a null receiver).
        if let Expr::MemberAccess(obj, method, _) = callee {
            if let Expr::Identifier(name, _) = obj.as_ref() {
                if !self.locals.contains_key(name.as_str())
                    && (self.class_infos.contains_key(name.as_str())
                        || name.starts_with(|c: char| c.is_uppercase()))
                {
                    return (self.compile_static_call(name, method, args)).map(Some);
                }
            }
        }
        // this._adj.containsKey(u), try all known container type prefixes.
        // This catches cases where the type inference returned "string" or
        // "unknown" instead of the actual container type.
        if let Expr::MemberAccess(obj, method, _) = callee {
            let resolved_method = match method.as_str() {
                "hasKey" => "containsKey",
                "matches" => "match",
                _ => method,
            };
            // Try the inferred type's own prefix first: the fixed order below
            // otherwise resolves `"a,b".split(",")` to Regex_split (same
            // arity, reversed argument order) before String is ever tried.
            let inferred_ty = self.infer_expr_type(obj);
            let inferred_prefix: &str = match inferred_ty.name() {
                "ArrayList" | "array" => "ArrayList",
                "HashMap" => "HashMap",
                "string" => "String",
                other => other,
            };
            for prefix in std::iter::once(inferred_prefix).chain(
                [
                    "ArrayList",
                    "HashMap",
                    "JsonValue",
                    "Regex",
                    "ZipFile",
                    "File",
                    "String",
                ]
                .into_iter()
                .filter(move |p| *p != inferred_prefix),
            ) {
                let native_name = format!("{}_{}", prefix, resolved_method);
                if native_bridge::is_native_function(&native_name) {
                    if let Ok(obj_val) = self.compile_expr(obj) {
                        let obj_t = self.infer_expr_type(obj);
                        let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                        let mut arg_types: Vec<Type> = Vec::new();
                        arg_vals.push(obj_val);
                        arg_types.push(obj_t);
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
                        if Self::is_container_mutator(&native_name) {
                            self.store_back_member_container(obj, result)?;
                        }
                        self.after_container_mutation(
                            &native_name,
                            obj,
                            args,
                            &arg_vals,
                            &arg_types,
                        )?;
                        return Ok(Some(result));
                    }
                }
            }
        }

        // Every dispatch path has been tried. A stdlib class method called on
        // a builtin container (for example `list.pop()`) has no native with
        // that name and no class instance to dispatch through, so the caller
        // would otherwise see a cryptic "unsupported call target". Name the
        // real receiver type in a diagnostic and yield a typed zero, matching
        // the VM's null-like result for a method it cannot resolve.
        if let Expr::MemberAccess(obj, method, _) = callee {
            let obj_ty = self.infer_expr_type(obj);
            let type_name = obj_ty.name();
            // A chained field receiver (`this.root.title()`) may lose its
            // declared type when the parent class is compiled later. A real
            // object pointer still identifies the call as an instance call.
            let object_receiver = self
                .compile_expr(obj)
                .map(|v| v.is_pointer_value())
                .unwrap_or(false);
            if matches!(type_name, "ArrayList" | "array" | "HashMap" | "Result" | "Variant")
                || object_receiver
            {
                let ret_ty = self
                    .generic_method_return(&obj_ty, method)
                    .or_else(|| self.resolve_method_return(type_name, method))
                    .unwrap_or_else(|| Type::simple("int"));
                let default = self
                    .sig_ret_llvm_type(Some(&ret_ty))?
                    .unwrap_or_else(|| self.context.i32_type().into())
                    .const_zero();
                eprintln!(
                    "codegen: method '{}' cannot be dispatched on '{}' receiver; emitting typed default",
                    method, type_name
                );
                return Ok(Some(default));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Declaration, Expr, InterfaceDecl, MethodSig, Span, Type};
    use crate::codegen::llvm::LocalVar;
    use inkwell::context::Context;

    /// A member call on a dynamic Variant receiver must dispatch through the
    /// real class whose vtable matches the stored object, never through
    /// Variant's own (unrelated) vtable.
    #[test]
    fn member_call_on_known_receiver_uses_real_vtable() {
        let source = r#"
            class Reader {
                public fn readLine(): string { return "line"; }
            }
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let ast = crate::parser::parse(tokens).expect("parse");
        let typed = crate::analyzer::analyze(&ast).expect("analyze");
        let class = typed
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Class(c) => Some(c.clone()),
                _ => None,
            })
            .expect("Reader class");

        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "variant_dispatch_test");
        backend.declare_natives();
        backend
            .class_decls
            .insert(class.name.clone(), class.clone());
        backend.compile_class_decl(&class).expect("compile class");
        backend
            .class_method_returns
            .entry("Reader".to_string())
            .or_default()
            .insert("readLine".to_string(), Type::simple("string"));

        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let slot_ty = context.struct_type(
            &[context.i64_type().into(), context.ptr_type(Default::default()).into()],
            false,
        );
        let slot = backend.builder.build_alloca(slot_ty, "reader").expect("alloca");
        backend.locals.insert(
            "reader".to_string(),
            LocalVar {
                ptr: slot,
                ty: slot_ty.into(),
                full_type: Some(Type::simple("Variant")),
                titrate_type: Some("Variant".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let call = Expr::MemberAccess(
            Box::new(Expr::Identifier("reader".to_string(), Span::unknown())),
            "readLine".to_string(),
            Span::unknown(),
        );
        let value = backend
            .try_compile_variant_member_call(&call, &[])
            .expect("dispatch")
            .expect("Variant member call should be dispatched");
        assert!(value.is_struct_value(), "string result expected: {:?}", value);
        backend.builder.build_return(None).expect("host return");

        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("variant.call.match0"), "{}", ir);
        assert!(backend.module.verify().is_ok(), "{}", ir);
    }

    /// A Variant receiver may match classes whose `write` returns a value and
    /// classes whose `write` is void. The void branch must contribute a zero of
    /// the unified result type instead of an i32 placeholder that cannot be
    /// coerced to `{ i64, ptr }`.
    #[test]
    fn variant_dispatch_unifies_void_and_value_returns() {
        let source = r#"
            class ValueWriter {
                public fn write(): string { return "x"; }
            }
            class VoidWriter {
                public fn write(): void { }
            }
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let ast = crate::parser::parse(tokens).expect("parse");
        let typed = crate::analyzer::analyze(&ast).expect("analyze");
        let classes: Vec<_> = typed
            .declarations
            .iter()
            .filter_map(|d| match d {
                Declaration::Class(c) => Some(c.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(classes.len(), 2);

        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "variant_void_return_test");
        for class in &classes {
            backend.class_decls.insert(class.name.clone(), class.clone());
            backend.compile_class_decl(class).expect("compile class");
        }
        backend
            .class_method_returns
            .entry("ValueWriter".to_string())
            .or_default()
            .insert("write".to_string(), Type::simple("string"));
        backend
            .class_method_returns
            .entry("VoidWriter".to_string())
            .or_default()
            .insert("write".to_string(), Type::simple("void"));

        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let slot_ty = context.struct_type(
            &[
                context.i64_type().into(),
                context.ptr_type(Default::default()).into(),
            ],
            false,
        );
        let slot = backend.builder.build_alloca(slot_ty, "writer").expect("alloca");
        backend.locals.insert(
            "writer".to_string(),
            LocalVar {
                ptr: slot,
                ty: slot_ty.into(),
                full_type: Some(Type::simple("Variant")),
                titrate_type: Some("Variant".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let call = Expr::MemberAccess(
            Box::new(Expr::Identifier("writer".to_string(), Span::unknown())),
            "write".to_string(),
            Span::unknown(),
        );
        let value = backend
            .try_compile_variant_member_call(&call, &[])
            .expect("dispatch")
            .expect("Variant member call should be dispatched");
        assert!(value.is_struct_value(), "unified result expected: {:?}", value);
        backend.builder.build_return(None).expect("host return");

        let ir = backend.module.print_to_string().to_string();
        assert!(backend.module.verify().is_ok(), "{}", ir);
    }

    fn setup<'ctx>(context: &'ctx Context, iface: &str) -> LlvmBackend<'ctx> {
        let mut backend = LlvmBackend::new(context, "iface_this_test");
        let ptr_ty = context.ptr_type(Default::default());
        let f = backend.module.add_function(
            "this_host",
            context.void_type().fn_type(&[ptr_ty.into()], false),
            None,
        );
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        backend.current_this = Some(f.get_nth_param(0).unwrap().into_pointer_value());
        backend.current_class_name = Some(iface.to_string());

        let names = [
            "hasNext",
            "next",
            "count",
            "collect",
            "sum",
            "product",
            "last",
            "max",
            "min",
        ];
        let methods: Vec<MethodSig> = names
            .iter()
            .map(|n| MethodSig {
                name: (*n).to_string(),
                params: vec![],
                return_type: Some(match *n {
                    "hasNext" => Type::simple("bool"),
                    "count" => Type::simple("int"),
                    "sum" | "product" => Type::simple("double"),
                    "collect" => Type::generic("ArrayList", vec![Type::simple("int")]),
                    _ => Type::simple("E"),
                }),
                body: None,
            })
            .collect();
        for m in &methods {
            backend.iface_method_sigs.insert(
                (iface.to_string(), m.name.clone()),
                IfaceMethodSig {
                    params: vec![],
                    ret: m.return_type.clone(),
                },
            );
        }
        backend.interface_decls.push(InterfaceDecl {
            name: iface.to_string(),
            type_params: vec![],
            parents: vec![],
            methods,
            span: Span::unknown(),
        });
        backend
    }

    fn this_call(name: &str) -> Expr {
        Expr::MemberAccess(
            Box::new(Expr::This(Span::unknown())),
            name.to_string(),
            Span::unknown(),
        )
    }

    #[test]
    fn qualified_receiver_resolves_bare_class_method_return() {
        // A receiver declared as `ValArray.GSlice` must still find the method
        // return type registered under the bare class name `GSlice`. Missing
        // this made `gs.getStrides()` infer as `int`, marshalling the
        // ArrayList slot as a scalar and corrupting `.size()`.
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "qualified_method_return");
        let mut methods = std::collections::HashMap::new();
        methods.insert(
            "getStrides".to_string(),
            Type::generic("ArrayList", vec![Type::simple("long")]),
        );
        backend.class_method_returns.insert("GSlice".to_string(), methods);
        let ty = backend
            .resolve_method_return("ValArray.GSlice", "getStrides")
            .expect("qualified receiver must resolve to the bare class");
        assert_eq!(ty.name(), "ArrayList");
    }

    #[test]
    fn interface_this_dispatches_has_next_and_next() {
        let context = Context::create();
        let mut backend = setup(&context, "Iterator");
        assert!(backend
            .try_compile_interface_this_call(&this_call("hasNext"), &[])
            .expect("hasNext")
            .is_some());
        assert!(backend
            .try_compile_interface_this_call(&this_call("next"), &[])
            .expect("next")
            .is_some());
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("iface.call.hasNext"), "{}", ir);
        assert!(ir.contains("iface.call.next"), "{}", ir);
    }

    #[test]
    fn interface_this_dispatches_other_iterator_default_methods() {
        let context = Context::create();
        let mut backend = setup(&context, "Iterator");
        let methods = ["count", "collect", "sum", "product", "last", "max", "min"];
        for name in methods {
            assert!(
                backend
                    .try_compile_interface_this_call(&this_call(name), &[])
                    .is_ok(),
                "{}",
                name
            );
        }
        let ir = backend.module.print_to_string().to_string();
        for name in methods {
            assert!(ir.contains(&format!("iface.call.{}", name)), "{}", name);
        }
    }

    #[test]
    fn interface_this_ignores_other_receivers_and_class_bodies() {
        let context = Context::create();
        let mut backend = setup(&context, "Iterator");
        let other = Expr::MemberAccess(
            Box::new(Expr::Identifier("x".to_string(), Span::unknown())),
            "hasNext".to_string(),
            Span::unknown(),
        );
        assert!(backend
            .try_compile_interface_this_call(&other, &[])
            .expect("non-this receiver")
            .is_none());
        assert!(backend
            .try_compile_interface_this_call(&Expr::Identifier("hasNext".to_string(), Span::unknown()), &[])
            .expect("bare identifier")
            .is_none());
        backend.current_class_name = Some("ArrayListIterator".to_string());
        assert!(backend
            .try_compile_interface_this_call(&this_call("hasNext"), &[])
            .expect("class body")
            .is_none());
    }

    /// A stdlib class method invoked on a builtin container has neither a
    /// native nor an object pointer to dispatch through. The fallback must
    /// name the real receiver type and still produce a typed value so the
    /// whole program compiles.
    #[test]
    fn unresolved_container_method_yields_typed_default() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "container_fallback");
        backend.declare_natives();
        let slot_ty = context.struct_type(
            &[context.i64_type().into(), context.ptr_type(Default::default()).into()],
            false,
        );
        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let slot = backend.builder.build_alloca(slot_ty, "list").expect("alloca");
        backend.locals.insert(
            "list".to_string(),
            LocalVar {
                ptr: slot,
                ty: slot_ty.into(),
                full_type: Some(Type::generic("ArrayList", vec![Type::simple("int")])),
                titrate_type: Some("ArrayList".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let call = Expr::MemberAccess(
            Box::new(Expr::Identifier("list".to_string(), Span::unknown())),
            "trimToSize".to_string(),
            Span::unknown(),
        );
        let value = backend
            .compile_call_member(&call, &[])
            .expect("fallback dispatch")
            .expect("container method must yield a default");
        assert!(value.is_int_value(), "expected int default: {:?}", value);
        assert_eq!(value.into_int_value().get_zero_extended_constant(), Some(0));
    }

    /// `ArrayList.add(index, value)` on an empty list must append first and
    /// rotate afterwards. The old get/set/add lowering indexed an empty list
    /// and produced a null container that faulted on the next read.
    #[test]
    fn arraylist_insert_appends_before_rotating() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "arraylist_insert");
        backend.declare_natives();
        let container_ty = native_bridge::titrate_array_type(&context);
        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let slot = backend.builder.build_alloca(container_ty, "list").expect("alloca");
        backend.builder.build_store(slot, container_ty.const_zero()).expect("store");
        backend.locals.insert(
            "list".to_string(),
            LocalVar {
                ptr: slot,
                ty: container_ty.into(),
                full_type: Some(Type::generic("ArrayList", vec![Type::simple("int")])),
                titrate_type: Some("ArrayList".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let obj = Expr::Identifier("list".to_string(), Span::unknown());
        let idx = Expr::Literal(crate::ast::Literal::Int(0), Span::unknown());
        let val = Expr::Literal(crate::ast::Literal::Int(9), Span::unknown());
        backend.compile_arraylist_insert(&obj, &idx, &val).expect("insert");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("insert.cond"), "insert loop missing: {}", ir);
        assert!(ir.contains("ArrayList_add"), "append missing: {}", ir);
        assert!(ir.contains("ArrayList_size"), "length probe missing: {}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    /// ArrayList.pop has no native shim; it must read the last element then
    /// remove it by index, not fall through to a typed default.
    #[test]
    fn arraylist_pop_reads_then_removes_last() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "arraylist_pop");
        backend.declare_natives();
        let container_ty = native_bridge::titrate_array_type(&context);
        let host = backend.module.add_function(
            "host",
            context.i32_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let slot = backend.builder.build_alloca(container_ty, "list").expect("alloca");
        backend.builder.build_store(slot, container_ty.const_zero()).expect("store");
        backend.locals.insert(
            "list".to_string(),
            LocalVar {
                ptr: slot,
                ty: container_ty.into(),
                full_type: Some(Type::generic("ArrayList", vec![Type::simple("int")])),
                titrate_type: Some("ArrayList".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let obj = Expr::Identifier("list".to_string(), Span::unknown());
        let value = backend
            .compile_arraylist_wrapper_method(&obj, "pop", &[])
            .expect("pop lowering");
        backend.builder.build_return(Some(&value)).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("ArrayList_get"), "pop must read the element: {}", ir);
        assert!(ir.contains("ArrayList_removeAt"), "pop must remove by index: {}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    /// `HashMap.get` with a Variant value type must keep the raw
    /// `{ value, marker }` payload; reading word 0 as a pointer turns `5` into
    /// address 5 and faults on the first Variant method call.
    #[test]
    fn hashmap_get_variant_keeps_payload() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "hm_variant");
        backend.declare_natives();
        let host = backend
            .module
            .add_function("host", context.void_type().fn_type(&[], false), None);
        backend
            .builder
            .position_at_end(context.append_basic_block(host, "entry"));
        let ty = context.struct_type(
            &[
                context.i64_type().into(),
                context.ptr_type(Default::default()).into(),
            ],
            false,
        );
        let slot = backend.builder.build_alloca(ty, "m").expect("alloca");
        backend.locals.insert(
            "m".to_string(),
            LocalVar {
                ptr: slot,
                ty: ty.into(),
                full_type: Some(Type::generic(
                    "HashMap",
                    vec![Type::simple("string"), Type::simple("Variant")],
                )),
                titrate_type: Some("HashMap".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let map = Expr::Identifier("m".to_string(), Span::unknown());
        let key = Expr::Literal(
            crate::ast::Literal::String("k".to_string()),
            Span::unknown(),
        );
        backend
            .compile_hashmap_get_typed(&map, &key, &Type::simple("Variant"))
            .expect("typed HashMap_get");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("map.get.variant"), "payload lost: {}", ir);
        assert!(
            ir.contains("map.get.value = select i1"),
            "variant payload must be selected as a struct: {}",
            ir
        );
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    /// HashMap.getOrDefault has no native shim; it must be lowered by
    /// composing containsKey + get + select instead of yielding a typed default.
    #[test]
    fn hashmap_get_or_default_composes_natives() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "hm_get_or_default");
        backend.declare_natives();
        let host = backend
            .module
            .add_function("host", context.i32_type().fn_type(&[], false), None);
        backend
            .builder
            .position_at_end(context.append_basic_block(host, "entry"));
        let ty = context.struct_type(
            &[
                context.i64_type().into(),
                context.ptr_type(Default::default()).into(),
            ],
            false,
        );
        let slot = backend.builder.build_alloca(ty, "m").expect("alloca");
        backend.builder.build_store(slot, ty.const_zero()).expect("store");
        backend.locals.insert(
            "m".to_string(),
            LocalVar {
                ptr: slot,
                ty: ty.into(),
                full_type: Some(Type::generic(
                    "HashMap",
                    vec![Type::simple("string"), Type::simple("int")],
                )),
                titrate_type: Some("HashMap".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let map = Expr::Identifier("m".to_string(), Span::unknown());
        let key = Expr::Literal(
            crate::ast::Literal::String("k".to_string()),
            Span::unknown(),
        );
        let default = Expr::Literal(crate::ast::Literal::Int(9), Span::unknown());
        let value = backend
            .compile_hashmap_wrapper_method(&map, "getOrDefault", &[key, default])
            .expect("getOrDefault lowering");
        backend
            .builder
            .build_return(Some(&value))
            .expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("HashMap_containsKey"), "missing containsKey: {}", ir);
        assert!(ir.contains("HashMap_get"), "missing get: {}", ir);
        assert!(ir.contains("map.getordefault"), "missing select: {}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    /// payload for boxed scalars instead of interpreting word 0 as an object
    /// pointer.
    #[test]
    fn arraylist_get_variant_keeps_payload() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "array_variant");
        backend.declare_natives();
        let host = backend
            .module
            .add_function("host", context.void_type().fn_type(&[], false), None);
        backend
            .builder
            .position_at_end(context.append_basic_block(host, "entry"));
        let ty = context.struct_type(
            &[
                context.i64_type().into(),
                context.ptr_type(Default::default()).into(),
            ],
            false,
        );
        let slot = backend.builder.build_alloca(ty, "a").expect("alloca");
        backend.locals.insert(
            "a".to_string(),
            LocalVar {
                ptr: slot,
                ty: ty.into(),
                full_type: Some(Type::generic("ArrayList", vec![Type::simple("Variant")])),
                titrate_type: Some("ArrayList".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let arr = Expr::Identifier("a".to_string(), Span::unknown());
        let idx = Expr::Literal(crate::ast::Literal::Int(0), Span::unknown());
        backend
            .compile_array_get_variant(&arr, &idx)
            .expect("typed ArrayList_get");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("vararr.value"), "payload lost: {}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    /// `ArrayList<Variant>.set` must write the two-word payload straight into
    /// the TitrateValue slot: marshalling it through the native runtime
    /// re-reads the pointer word as element data and drops a class-backed
    /// Variant's instance.
    #[test]
    fn arraylist_slot_set_preserves_variant_payload() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "slot_set");
        backend.declare_natives();
        let host = backend
            .module
            .add_function("host", context.void_type().fn_type(&[], false), None);
        backend
            .builder
            .position_at_end(context.append_basic_block(host, "entry"));
        let ty = native_bridge::titrate_array_type(&context);
        let list = backend.builder.build_alloca(ty, "a").expect("alloca");
        backend.builder.build_store(list, ty.const_zero()).expect("store");
        backend.locals.insert(
            "a".to_string(),
            LocalVar {
                ptr: list,
                ty: ty.into(),
                full_type: Some(Type::generic("ArrayList", vec![Type::simple("Variant")])),
                titrate_type: Some("ArrayList".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let value = backend.builder.build_alloca(ty, "v").expect("alloca");
        backend.builder.build_store(value, ty.const_zero()).expect("store");
        backend.locals.insert(
            "v".to_string(),
            LocalVar {
                ptr: value,
                ty: ty.into(),
                full_type: Some(Type::simple("Variant")),
                titrate_type: Some("Variant".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let obj = Expr::Identifier("a".to_string(), Span::unknown());
        let args = [
            Expr::Literal(crate::ast::Literal::Int(0), Span::unknown()),
            Expr::Identifier("v".to_string(), Span::unknown()),
        ];
        let result = backend
            .try_compile_arraylist_slot_store(&obj, "set", &args)
            .expect("slot set");
        assert!(result.is_some(), "Variant element set must be lowered directly");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("slot.payload"), "payload not stored: {}", ir);
        assert!(!ir.contains("ArrayList_set"), "must not round-trip the runtime: {}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    /// A boxed numeric Variant reaches a member call as a `{ i64, ptr }`
    /// slot, not as a Variant instance. The scalar accessor must read word 0
    /// instead of dereferencing word 1 as an object pointer.
    #[test]
    fn variant_payload_asint_reads_numeric_word() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "variant_payload");
        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let slot_ty = context.struct_type(
            &[context.i64_type().into(), context.ptr_type(Default::default()).into()],
            false,
        );
        let slot = backend.builder.build_alloca(slot_ty, "v").expect("alloca");
        let boxed = slot_ty.const_named_struct(&[
            context.i64_type().const_int(258, false).into(),
            context.ptr_type(Default::default()).const_null().into(),
        ]);
        backend.builder.build_store(slot, boxed).expect("store");
        backend.locals.insert(
            "v".to_string(),
            LocalVar {
                ptr: slot,
                ty: slot_ty.into(),
                full_type: Some(Type::simple("Variant")),
                titrate_type: Some("Variant".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let call = Expr::MemberAccess(
            Box::new(Expr::Identifier("v".to_string(), Span::unknown())),
            "asInt".to_string(),
            Span::unknown(),
        );
        let value = backend
            .try_compile_variant_payload_call(&call, &[])
            .expect("variant dispatch")
            .expect("boxed scalar must be dispatched");
        assert!(value.is_int_value(), "expected a scalar: {:?}", value);
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("variant.num"), "payload word not read: {}", ir);
        assert!(!ir.contains("Variant_asInt"), "must not deref the tag word: {}", ir);
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    /// `Variant.toString()` on a raw string payload must render the payload,
    /// not dispatch through the Variant vtable (which reads string bytes as an
    /// object pointer and faults).
    #[test]
    fn variant_payload_tostring_renders_payload() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "variant_tostring");
        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let slot_ty = context.struct_type(
            &[context.i64_type().into(), context.ptr_type(Default::default()).into()],
            false,
        );
        let slot = backend.builder.build_alloca(slot_ty, "v").expect("alloca");
        let text = backend.make_string_global("value");
        backend
            .builder
            .build_store(
                slot,
                slot_ty.const_named_struct(&[
                    context.i64_type().const_int(5, false).into(),
                    text.ptr.into(),
                ]),
            )
            .expect("store");
        backend.locals.insert(
            "v".to_string(),
            LocalVar {
                ptr: slot,
                ty: slot_ty.into(),
                full_type: Some(Type::simple("Variant")),
                titrate_type: Some("Variant".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let call = Expr::MemberAccess(
            Box::new(Expr::Identifier("v".to_string(), Span::unknown())),
            "toString".to_string(),
            Span::unknown(),
        );
        backend
            .try_compile_variant_payload_call(&call, &[])
            .expect("variant dispatch")
            .expect("raw Variant payload must be dispatched");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("boxed."), "payload not rendered: {}", ir);
        assert!(
            !ir.contains("Variant_toString"),
            "must not dispatch raw payload through Variant vtable: {}",
            ir
        );
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }

    /// A variable declared with a module-qualified type must resolve the
    /// member call against the bare class name used at declaration time.
    #[test]
    fn qualified_receiver_member_call_resolves() {
        let source = r#"
            class CodecvtUtf8 {
                public fn fromBytes(): int { return 1; }
            }
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let ast = crate::parser::parse(tokens).expect("parse");
        let typed = crate::analyzer::analyze(&ast).expect("analyze");
        let class = typed
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Class(c) => Some(c.clone()),
                _ => None,
            })
            .expect("CodecvtUtf8 class");

        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "qualified_receiver");
        backend.declare_natives();
        backend.class_decls.insert(class.name.clone(), class.clone());
        backend.compile_class_decl(&class).expect("compile class");

        let slot_ty = context.ptr_type(Default::default());
        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let slot = backend.builder.build_alloca(slot_ty, "c").expect("alloca");
        backend.locals.insert(
            "c".to_string(),
            LocalVar {
                ptr: slot,
                ty: slot_ty.into(),
                full_type: Some(Type::simple("Codecvt.CodecvtUtf8")),
                titrate_type: Some("Codecvt.CodecvtUtf8".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let call = Expr::MemberAccess(
            Box::new(Expr::Identifier("c".to_string(), Span::unknown())),
            "fromBytes".to_string(),
            Span::unknown(),
        );
        let value = backend
            .compile_call_member(&call, &[])
            .expect("qualified dispatch")
            .expect("method must resolve");
        assert!(value.is_int_value(), "expected int result: {:?}", value);
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("CodecvtUtf8_fromBytes(ptr"), "{}", ir);
    }

    /// A container mutator on `child.maps` must write back through the
    /// mangled specialization's field layout, not the bare source class.
    #[test]
    fn generic_field_container_writeback_uses_mangled_class() {
        let source = r#"
            class Box<T> {
                public ArrayList<int> items;
            }
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let ast = crate::parser::parse(tokens).expect("parse");
        let typed = crate::analyzer::analyze(&ast).expect("analyze");
        let class = typed
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Class(c) => Some(c.clone()),
                _ => None,
            })
            .expect("Box class");

        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "field_writeback");
        backend.declare_natives();
        backend.class_decls.insert(class.name.clone(), class.clone());
        backend.compile_class_decl(&class).expect("compile class");
        let box_int = Type::generic("Box", vec![Type::simple("int")]);
        let mangled = backend.resolve_mono_class(&box_int).expect("specialize");
        assert!(backend.class_infos.contains_key(&mangled), "{}", mangled);
        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(host, "entry");
        backend.builder.position_at_end(entry);
        let ptr_ty = context.ptr_type(Default::default());
        let this_ptr = backend
            .builder
            .build_alloca(ptr_ty, "box")
            .expect("alloca");
        backend.builder
            .build_store(this_ptr, ptr_ty.const_null())
            .expect("store null object");
        backend.locals.insert(
            "box".to_string(),
            LocalVar {
                ptr: this_ptr,
                ty: ptr_ty.into(),
                full_type: Some(box_int),
                titrate_type: Some("Box".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let i64_ty = context.i64_type();
        let container = context
            .struct_type(&[i64_ty.into(), ptr_ty.into()], false)
            .const_named_struct(&[
                i64_ty.const_int(3, false).into(),
                ptr_ty.const_null().into(),
            ]);
        let receiver = Expr::MemberAccess(
            Box::new(Expr::Identifier("box".to_string(), Span::unknown())),
            "items".to_string(),
            Span::unknown(),
        );
        backend
            .store_back_member_container(&receiver, container.into())
            .expect("writeback");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("store { i64, ptr }"), "no field store: {}", ir);
        assert!(ir.contains("items.store.gep"), "wrong receiver layout: {}", ir);
    }

    /// Several modules may declare a class with the same name, so the bare
    /// `Class_method` symbol can be an overload of another arity. Resolution
    /// must skip it and find the arity-matching mangled overload.
    #[test]
    fn resolve_method_fn_by_arity_skips_wrong_arity_bare_symbol() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "method_arity");
        let ptr_ty = context.ptr_type(Default::default());
        let i32_ty = context.i32_type();
        let wrong = backend.module.add_function(
            "Foo_get",
            i32_ty.fn_type(&[ptr_ty.into(), i32_ty.into()], false),
            None,
        );
        let right = backend.module.add_function(
            "Foo_get__a3",
            i32_ty.fn_type(&[ptr_ty.into(), i32_ty.into(), i32_ty.into()], false),
            None,
        );
        // Poison the arity-keyed map with the wrong-arity function.
        backend
            .fn_overloads
            .insert(("Foo_get".to_string(), 3), wrong);
        let got = backend
            .resolve_method_fn_by_arity("Foo_get", 3)
            .expect("must find the arity-3 overload");
        assert_eq!(got, right);
    }

    /// A builtin container's stdlib wrapper method forwards to `this.map`.
    /// When that wrapper symbol is present in the module, a native container
    /// method of the same name must still be preferred: a native-map handle
    /// cast to HashMap has no wrapper object behind `this`.
    #[test]
    fn container_native_preferred_over_wrapper_symbol() {
        let context = Context::create();
        let mut backend = LlvmBackend::new(&context, "container_native");
        backend.declare_natives();
        // Simulate the compiled `HashMap.keys` wrapper method.
        backend
            .module
            .add_function("HashMap_keys", context.void_type().fn_type(&[], false), None);
        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        backend
            .builder
            .position_at_end(context.append_basic_block(host, "entry"));
        let slot_ty = context.struct_type(
            &[
                context.i64_type().into(),
                context.ptr_type(Default::default()).into(),
            ],
            false,
        );
        let slot = backend.builder.build_alloca(slot_ty, "m").expect("alloca");
        backend.builder.build_store(slot, slot_ty.const_zero()).expect("store");
        backend.locals.insert(
            "m".to_string(),
            LocalVar {
                ptr: slot,
                ty: slot_ty.into(),
                full_type: Some(Type::generic(
                    "HashMap",
                    vec![Type::simple("string"), Type::simple("Variant")],
                )),
                titrate_type: Some("HashMap".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let call = Expr::MemberAccess(
            Box::new(Expr::Identifier("m".to_string(), Span::unknown())),
            "keys".to_string(),
            Span::unknown(),
        );
        backend
            .compile_call_member(&call, &[])
            .expect("native dispatch")
            .expect("keys must yield a value");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("HashMap_keys"),
            "the native name must reach the bridge: {}",
            ir
        );
        assert!(
            !ir.contains("call void @HashMap_keys("),
            "must not dispatch to the wrapper method: {}",
            ir
        );
        assert!(
            ir.contains("titrate_native_call_out"),
            "native call missing: {}",
            ir
        );
        assert!(backend.module.verify().is_ok(), "invalid IR: {}", ir);
    }
}
