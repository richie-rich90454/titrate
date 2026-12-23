// Object construction, field access, and casts

use super::native_bridge;
use super::types as llvm_types;
use super::vtable::{basic_metadata_to_basic_type, create_interface_vtable, emit_as_cast, emit_field_access, emit_interface_fat_ptr, emit_is_check, emit_new_allocation};
use super::LlvmBackend;
use crate::ast::{ClassMember, Expr, Type};
use inkwell::AddressSpace;
use inkwell::types::BasicTypeEnum;
use inkwell::values::{BasicValueEnum, IntValue, PointerValue};
use std::collections::HashMap;

impl<'ctx> LlvmBackend<'ctx> {
    /// Resolve a possibly module-qualified class name (`Module.Inner` /
    /// `Module::Inner`) to the bare name classes are registered under.
    /// Source references may be qualified while declarations are not; exact
    /// keys win so a genuinely qualified registered name still resolves.
    pub(super) fn resolve_class_name(&self, name: &str) -> String {
        if self.class_infos.contains_key(name) || self.class_decls.contains_key(name) {
            return name.to_string();
        }
        let mut rest = name;
        while let Some((_, suffix)) = rest.split_once('.').or_else(|| rest.split_once("::")) {
            rest = suffix;
            if self.class_infos.contains_key(rest) || self.class_decls.contains_key(rest) {
                return rest.to_string();
            }
        }
        // A variable may be annotated with its module's name (`Uuid`) while
        // the module exports a differently-cased class (`UUID`). Accept a
        // unique case-insensitive match instead of failing on the layout.
        let mut matches: Vec<String> = Vec::new();
        for k in self.class_infos.keys().chain(self.class_decls.keys()) {
            if k.eq_ignore_ascii_case(rest) && !matches.iter().any(|m| m == k) {
                matches.push(k.clone());
            }
        }
        if matches.len() == 1 {
            return matches.remove(0);
        }
        name.to_string()
    }

    /// Compile a `new ClassName(args)` expression.
    pub(super) fn compile_new(
        &mut self,
        type_name: &crate::ast::Type,
        args: &[Expr],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let class_name = type_name.name();

        // Handle built-in container types via native bridge.
        if class_name == "ArrayList" || class_name == "HashMap" {
            let native_name = format!("{}_new", class_name);
            let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
            let mut arg_tys: Vec<crate::ast::Type> = Vec::new();
            for arg in args {
                arg_vals.push(self.compile_expr(arg)?);
                arg_tys.push(self.infer_expr_type(arg));
            }
            // Call the native function and ensure the result is a {i64, ptr} struct.
            let result = self.compile_native_call_declared(
                &native_name,
                &arg_vals,
                &arg_tys,
                Some(type_name),
            )?;
            // If the native bridge returned a non-struct (e.g., i32 due to incorrect type inference),
            // bitcast it to the expected {i64, ptr} container type.
            if !result.is_struct_value() {
                let string_ty = llvm_types::string_type(self.context).into_struct_type();
                let i64_val = if result.is_int_value() {
                    self.builder
                        .build_int_z_extend(
                            result.into_int_value(),
                            self.context.i64_type(),
                            "new.pad",
                        )
                        .map_err(|e| format!("build_int_z_extend failed: {:?}", e))?
                } else {
                    self.context.i64_type().const_int(0, false)
                };
                let sv = self
                    .builder
                    .build_insert_value(
                        self.builder
                            .build_insert_value(string_ty.const_zero(), i64_val, 0, "new.len")
                            .map_err(|e| format!("insert failed: {:?}", e))?,
                        self.context.ptr_type(AddressSpace::default()).const_null(),
                        1,
                        "new.ptr",
                    )
                    .map_err(|e| format!("insert failed: {:?}", e))?;
                match sv {
                    inkwell::values::AggregateValueEnum::StructValue(s) => {
                        Ok(BasicValueEnum::StructValue(s))
                    }
                    _ => Err("expected struct".into()),
                }
            } else {
                Ok(result)
            }
        } else {
            // Monomorphize generic instantiations (e.g. Box<int>) so the
            // rest of this path works with the specialized class.
            let effective = self.resolve_mono_class(type_name)?;
            let class_name = self.resolve_class_name(&effective);
            let class_name = class_name.as_str();
            // A `new B(...)` in a method of class A can be lowered before B's
            // declaration pass (imports compile in load order). B's ClassInfo
            // is then only a skeleton with no vtable or constructor, so this
            // allocation would be an uninitialized object whose first virtual
            // call dereferences a null vtable. Finish B on demand.
            if !self.classes_compiled.contains(class_name)
                && !self.classes_compiling.contains(class_name)
            {
                if let Some(decl) = self.class_decls.get(class_name).cloned() {
                    if decl.type_params.is_empty() {
                        let saved_block = self.builder.get_insert_block();
                        self.compile_class_decl(&decl)?;
                        if let Some(block) = saved_block {
                            self.builder.position_at_end(block);
                        }
                    }
                }
            }
            // Try class_infos first.
            if let Some(mut class_info) = self.class_infos.get(class_name).cloned() {
                // A skeleton ClassInfo (a class allocated while its own
                // declaration pass is still running) may not carry the vtable
                // global yet. Without it the instance's first word stays null
                // and every virtual dispatch on the object dereferences
                // address zero. Materialize the vtable now; the declaration
                // pass later reuses the same named global and fills it.
                if class_info.vtable_global.is_none() {
                    class_info.vtable_global = self
                        .module
                        .get_global(&format!("_vtable_{}", class_name));
                }
                if class_info.vtable_global.is_none() && !class_info.method_names.is_empty() {
                    let mut method_functions = std::collections::HashMap::new();
                    for method in &class_info.method_names {
                        if let Some(f) =
                            self.module.get_function(&format!("{}_{}", class_name, method))
                        {
                            method_functions.insert(method.clone(), f);
                        }
                    }
                    class_info.vtable_global = super::vtable::create_vtable_global(
                        self.context,
                        &self.module,
                        class_name,
                        &class_info.method_names,
                        &method_functions,
                    );
                }
                // Pick the constructor whose arity matches this `new`; the
                // single ClassInfo slot holds only the first declaration and
                // would otherwise bind a wrong-arity overload.
                let ctor = self
                    .resolve_user_fn(&format!("{}_new", class_name), args.len() + 1)
                    .or(class_info.constructor);
                let arg_vals = match ctor {
                    Some(ctor_fn) => {
                        let ctor_params = self.method_decl_params(class_name, "init");
                        let vals =
                            self.build_this_call_args(ctor_fn, ctor_params.as_deref(), args)?;
                        // The VM tolerates an arity mismatch on `new`: missing
                        // arguments arrive as null and extra ones are dropped
                        // with the callee frame. Mirror that exactly.
                        let expected = ctor_fn.get_type().get_param_types().len();
                        let mut vals = vals;
                        vals.truncate(expected.saturating_sub(1));
                        while vals.len() + 1 < expected {
                            let idx = vals.len() + 1;
                            let zero: BasicValueEnum = match ctor_fn
                                .get_type()
                                .get_param_types()
                                .get(idx)
                                .copied()
                                .and_then(basic_metadata_to_basic_type)
                            {
                                Some(BasicTypeEnum::IntType(t)) => t.const_zero().into(),
                                Some(BasicTypeEnum::FloatType(t)) => t.const_zero().into(),
                                Some(BasicTypeEnum::PointerType(t)) => t.const_null().into(),
                                Some(BasicTypeEnum::StructType(t)) => t.const_zero().into(),
                                Some(BasicTypeEnum::ArrayType(t)) => t.const_zero().into(),
                                Some(BasicTypeEnum::VectorType(t)) => t.const_zero().into(),
                                Some(BasicTypeEnum::ScalableVectorType(t)) => {
                                    t.const_zero().into()
                                }
                                None => self.context.i32_type().const_zero().into(),
                            };
                            vals.push(zero);
                        }
                        vals
                    }
                    None => {
                        let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                        for arg in args {
                            arg_vals.push(self.compile_expr(arg)?);
                        }
                        arg_vals
                    }
                };
                return emit_new_allocation(
                    self.context,
                    &self.builder,
                    &self.module,
                    &class_info,
                    ctor,
                    &arg_vals,
                );
            }
            // Fallback for imported classes: try ClassName_new as a native function.
            let native_name = format!("{}_new", class_name);
            if native_bridge::is_native_function(&native_name) {
                let mut arg_vals: Vec<BasicValueEnum> = Vec::new();
                let mut arg_tys: Vec<crate::ast::Type> = Vec::new();
                for arg in args {
                    arg_vals.push(self.compile_expr(arg)?);
                    arg_tys.push(self.infer_expr_type(arg));
                }
                return self.compile_native_call_declared(
                    &native_name,
                    &arg_vals,
                    &arg_tys,
                    Some(type_name),
                );
            }
            // A `new Generic<T>(...)` inside a generic default method has no
            // concrete instantiation. Such code is compiled but not executed;
            // hand back an opaque null pointer to keep the IR well-formed.
            if type_name.params().iter().any(super::fn_sig_has_type_param) {
                let ptr_ty = self.context.ptr_type(AddressSpace::default());
                return Ok(ptr_ty.const_null().into());
            }
            // Unknown classes are rejected by the analyzer, so reaching here
            // means an internal error. Report it honestly instead of
            // emitting a null pointer that would fail far from the cause.
            Err(format!(
                "codegen: unknown class in new expression: {}",
                class_name
            ))
        }
    }

    /// Whether `class` is `base` or inherits from it (walking the parent chain
    /// through compiled infos, falling back to declarations for a parent that
    /// has not been compiled yet).
    fn is_descendant_class(&self, class: &str, base: &str) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut cur = self.class_infos.get(class).and_then(|i| i.parent.clone());
        while let Some(parent) = cur {
            if parent == base {
                return true;
            }
            if !seen.insert(parent.clone()) {
                break;
            }
            cur = self
                .class_infos
                .get(&parent)
                .and_then(|p| p.parent.clone())
                .or_else(|| {
                    self.class_decls
                        .get(&parent)
                        .and_then(|d| d.parent.as_ref())
                        .map(|t| self.resolve_class_name(t.name()))
                });
        }
        false
    }

    /// Every compiled subclass of `base` that declares `field`, sorted by name.
    /// Mirrors the VM, which resolves a field by name on the runtime instance
    /// regardless of the receiver's static type.
    fn subclass_field_candidates(
        &self,
        base: &str,
        field: &str,
    ) -> Vec<super::vtable::ClassInfo<'ctx>> {
        let mut out: Vec<super::vtable::ClassInfo<'ctx>> = self
            .class_infos
            .values()
            .filter(|info| {
                info.name != base
                    && info.fields.iter().any(|(n, _)| n == field)
                    && self.is_descendant_class(&info.name, base)
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Whether two class infos place `field` at the same byte offset: same GEP
    /// index and an identical struct prefix up to and including that index.
    fn same_field_slot(
        a: &super::vtable::ClassInfo<'ctx>,
        ia: u32,
        b: &super::vtable::ClassInfo<'ctx>,
        ib: u32,
    ) -> bool {
        if ia != ib {
            return false;
        }
        let fa = a.struct_type.get_field_types();
        let fb = b.struct_type.get_field_types();
        let end = ia as usize + 1;
        fa.len() >= end && fb.len() >= end && fa[..end] == fb[..end]
    }

    /// Resolve a field access that the static receiver class does not declare
    /// by looking at its subclasses, like the VM's dynamic field map.
    ///
    /// When every candidate places the field at the same slot, emit one GEP.
    /// Otherwise dispatch on the object's vtable at runtime so each subclass
    /// loads the field from its own layout.
    fn emit_subclass_field_access(
        &self,
        obj_ptr: PointerValue<'ctx>,
        base: &str,
        field: &str,
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let candidates = self.subclass_field_candidates(base, field);
        if candidates.is_empty() {
            return Ok(None);
        }
        let first = &candidates[0];
        let first_idx = match super::vtable::field_index(first, field) {
            Some(idx) => idx,
            None => return Ok(None),
        };
        let same_slot = candidates.iter().all(|c| {
            super::vtable::field_index(c, field)
                .is_some_and(|idx| Self::same_field_slot(first, first_idx, c, idx))
        });
        if same_slot {
            eprintln!(
                "codegen: field '{}' not found in class '{}'; resolving through subclass '{}'",
                field, base, first.name
            );
            return emit_field_access(self.context, &self.builder, first, obj_ptr, field)
                .map(Some);
        }
        eprintln!(
            "codegen: field '{}' not found in class '{}'; dispatching at runtime across {} subclasses",
            field,
            base,
            candidates.len()
        );
        self.emit_vtable_field_dispatch(obj_ptr, field, &candidates)
            .map(Some)
    }

    /// Runtime field load: compare the object's vtable against each candidate
    /// subclass and load from the matching layout, with a zero fallback (the VM
    /// returns Null for a field absent from the runtime class).
    fn emit_vtable_field_dispatch(
        &self,
        obj_ptr: PointerValue<'ctx>,
        field: &str,
        candidates: &[super::vtable::ClassInfo<'ctx>],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        // The phi needs one result type, so every candidate must agree on the
        // field's LLVM type.
        let mut result_ty: Option<BasicTypeEnum<'ctx>> = None;
        for c in candidates {
            let idx = super::vtable::field_index(c, field).ok_or_else(|| {
                format!("codegen: field '{}' missing from candidate '{}'", field, c.name)
            })?;
            let ty = c
                .struct_type
                .get_field_type_at_index(idx)
                .ok_or_else(|| format!("codegen: field '{}.{}' has no type slot", c.name, field))?;
            match result_ty {
                None => result_ty = Some(ty),
                Some(t) if t == ty => {}
                Some(t) => {
                    return Err(format!(
                        "codegen: field '{}' has conflicting types across subclasses ('{}' vs '{}')",
                        field,
                        t.print_to_string().to_string(),
                        ty.print_to_string().to_string()
                    ))
                }
            }
        }
        let result_ty = result_ty
            .ok_or_else(|| format!("codegen: no type for dispatched field '{}'", field))?;
        let current = self
            .builder
            .get_insert_block()
            .ok_or_else(|| "codegen: field dispatch outside a function".to_string())?;

        let merge = self.context.insert_basic_block_after(current, "field.dyn.merge");
        let vtable = self
            .builder
            .build_load(i8_ptr, obj_ptr, "field.dyn.vtable")
            .map_err(|e| format!("field dispatch vtable load failed: {:?}", e))?
            .into_pointer_value();

        let mut incoming: Vec<(BasicValueEnum<'ctx>, inkwell::basic_block::BasicBlock<'ctx>)> =
            Vec::new();
        let mut cur = current;
        for (i, c) in candidates.iter().enumerate() {
            let vt = c.vtable_global.ok_or_else(|| {
                format!(
                    "codegen: cannot dispatch field '{}' at runtime: class '{}' has no vtable",
                    field, c.name
                )
            })?;
            let vt_ptr = vt.as_pointer_value().const_cast(i8_ptr);
            self.builder.position_at_end(cur);
            let cmp = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    vtable,
                    vt_ptr,
                    &format!("field.dyn.is.{}", c.name),
                )
                .map_err(|e| format!("field dispatch vtable compare failed: {:?}", e))?;
            let match_bb = self
                .context
                .insert_basic_block_after(cur, &format!("field.dyn.match.{}", i));
            let next_bb = self
                .context
                .insert_basic_block_after(match_bb, &format!("field.dyn.next.{}", i));
            self.builder
                .build_conditional_branch(cmp, match_bb, next_bb)
                .map_err(|e| format!("field dispatch branch failed: {:?}", e))?;
            self.builder.position_at_end(match_bb);
            let val = emit_field_access(self.context, &self.builder, c, obj_ptr, field)?;
            self.builder
                .build_unconditional_branch(merge)
                .map_err(|e| format!("field dispatch branch to merge failed: {:?}", e))?;
            incoming.push((val, match_bb));
            cur = next_bb;
        }
        self.builder.position_at_end(cur);
        let zero = zero_of_type(result_ty);
        self.builder
            .build_unconditional_branch(merge)
            .map_err(|e| format!("field dispatch fallback branch failed: {:?}", e))?;
        incoming.push((zero, cur));

        self.builder.position_at_end(merge);
        let phi = self
            .builder
            .build_phi(result_ty, "field.dyn")
            .map_err(|e| format!("field dispatch phi failed: {:?}", e))?;
        let refs: Vec<(&dyn inkwell::values::BasicValue<'ctx>, inkwell::basic_block::BasicBlock<'ctx>)> =
            incoming
                .iter()
                .map(|(v, bb)| (v as &dyn inkwell::values::BasicValue<'ctx>, *bb))
                .collect();
        phi.add_incoming(&refs);
        Ok(phi.as_basic_value())
    }

    /// LLVM type of `field` as declared by `class_name` in `class_decls`, even
    /// when the surviving `ClassInfo` came from a same-named class in another
    /// module. Returns `None` when no declaration knows the field.
    fn declared_field_llvm_type(&self, class_name: &str, field: &str) -> Option<BasicTypeEnum<'ctx>> {
        let decl = self.class_decls.get(class_name)?;
        for member in &decl.members {
            if let ClassMember::Field(f) = member {
                if f.name == field {
                    return self.class_field_llvm_type(&f.typ).ok();
                }
            }
        }
        None
    }

    /// Compile a member access expression: obj.field
    pub(super) fn compile_member_access(
        &mut self,
        object: &Expr,
        field: &str,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        // Cross-module constant access (`PlistLib.FMT_XML`): the object is a
        // module/class qualifier, not a value, so load the module global. Only
        // when the qualifier is neither a local nor a global itself, so real
        // field access on variables is unaffected.
        if let Expr::Identifier(obj_name, _) = object {
            if !self.locals.contains_key(obj_name.as_str())
                && self.global_key(obj_name.as_str()).is_none()
            {
                if let Some(g) = self
                    .global_key(field)
                    .and_then(|key| self.globals.get(&key))
                {
                    let (ptr, ty) = (g.ptr, g.ty);
                    return self
                        .builder
                        .build_load(ty, ptr, field)
                        .map_err(|e| format!("build_load module const '{}' failed: {:?}", field, e));
                }
            }
        }
        let obj_val = self.compile_expr(object)?;
        // Tuple element access (`pair.0`): a tuple lowers to a plain LLVM
        // struct, so a numeric field is a struct slot, not a class member.
        if matches!(self.infer_expr_type(object), Type::Tuple(_)) {
            if let Ok(idx) = field.parse::<u32>() {
                return super::tuple_codegen::emit_tuple_field_access(
                    &self.builder,
                    obj_val,
                    idx,
                );
            }
        }
        let obj_ptr_opt = if obj_val.is_pointer_value() {
            Some(obj_val.into_pointer_value())
        } else if obj_val.is_struct_value() && self.is_string_struct(&obj_val) {
            // A class element read from a generic ArrayList arrives as a
            // { i64, ptr } struct; field 1 holds the object pointer.
            obj_val.into_struct_value()
                .get_type()
                .get_field_type_at_index(1)
                .and_then(|_| {
                    self.builder.build_extract_value(obj_val.into_struct_value(), 1, "obj.ptr").ok()
                })
                .and_then(|v| if v.is_pointer_value() { Some(v.into_pointer_value()) } else { None })
        } else {
            None
        };
        if let Some(obj_ptr) = obj_ptr_opt {
            let obj_type = self.infer_expr_type(object);
            let effective = self.resolve_mono_class(&obj_type)?;
            let class_name = self.resolve_class_name(&effective);
            if let Some(class_info) = self.class_infos.get(&class_name).cloned() {
                match emit_field_access(self.context, &self.builder, &class_info, obj_ptr, field) {
                    Ok(v) => return Ok(v),
                    Err(e) => {
                        // A base-typed receiver can hold a subclass at runtime
                        // (`body: MimeBase` is really a MimeMultipart, guarded
                        // by `isMultipart()`). The VM resolves the field by
                        // name on the runtime instance; native mirrors that by
                        // walking the subclasses (same slot: one GEP; otherwise
                        // a vtable dispatch).
                        if let Some(v) =
                            self.emit_subclass_field_access(obj_ptr, &class_name, field)?
                        {
                            return Ok(v);
                        }
                        // Two modules can declare the same class name; only one
                        // ClassInfo survives, but `class_decls` may still hold
                        // the declaration that owns this field. Keep the value
                        // typed from that declaration instead of failing the
                        // whole compilation for code that may never run.
                        if let Some(field_ty) = self.declared_field_llvm_type(&class_name, field) {
                            eprintln!(
                                "codegen: {}; emitting typed zero for field '{}.{}'",
                                e, class_name, field
                            );
                            return Ok(zero_of_type(field_ty));
                        }
                        return Err(e);
                    }
                }
            }
            // The class may simply not be compiled yet (declared in a module
            // loaded after the accessing class). Compile it on demand and
            // restore our insertion point: class compilation moves the builder.
            let saved_block = self.builder.get_insert_block();
            self.ensure_class_compiled(&class_name)?;
            if let Some(block) = saved_block {
                self.builder.position_at_end(block);
            }
            if let Some(class_info) = self.class_infos.get(&class_name).cloned() {
                match emit_field_access(self.context, &self.builder, &class_info, obj_ptr, field) {
                    Ok(v) => return Ok(v),
                    Err(e) => {
                        if let Some(v) =
                            self.emit_subclass_field_access(obj_ptr, &class_name, field)?
                        {
                            return Ok(v);
                        }
                        return Err(e);
                    }
                }
            }
            // A referenced type may come from a module that was never imported
            // (Model.evaluate mentions Tensor without importing it), so the
            // class is genuinely absent from this compilation. Keep the IR
            // well-formed with an opaque null and make the gap visible; the
            // enclosing function is compiled but cannot be executed safely.
            eprintln!(
                "codegen: member access on uncompiled class: {} (field '{}'); emitting null",
                class_name, field
            );
            return Ok(self.context.ptr_type(AddressSpace::default()).const_null().into());
        }
        // If the value is a null pointer (from unknown type), return null.
        if obj_val.is_int_value() {
            let ptr_ty = self.context.ptr_type(AddressSpace::default());
            return Ok(ptr_ty.const_null().into());
        }
        Err(format!(
            "codegen: member access on non-pointer value: {:?}",
            object
        ))
    }

    /// Compile a `this` expression.
    pub(super) fn compile_this(&self, _span: &crate::ast::Span) -> Result<BasicValueEnum<'ctx>, String> {
        match self.current_this {
            Some(this_ptr) => Ok(this_ptr.into()),
            None => Err("codegen: 'this' used outside of a method".to_string()),
        }
    }

    /// Compile an `is` type check expression.
    pub(super) fn compile_is(
        &mut self,
        obj: &Expr,
        ty: &crate::ast::Type,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let type_name = ty.name();
        // Interface targets (`obj is SomeInterface`) are handled with the
        // class checks below: every class implementing the interface,
        // directly or transitively, contributes its vtable to the match set.
        // Primitive type checks (e.g. `value is bool` on a Variant): the
        // runtime tag is not available for opaque Variant values, so use the
        // statically inferred type as a best-effort approximation.
        //
        // `is Variant` is special: the stdlib `Variant` class lowers into the
        // builtin `{ i64, ptr }` slot with its instance pointer in field 1,
        // sharing the shape with boxed scalars. Only a matching vtable
        // identifies a real Variant object.
        if self.resolve_class_name(type_name) == "Variant" {
            let obj_val = self.compile_expr(obj)?;
            if obj_val.is_struct_value() && self.is_string_struct(&obj_val) {
                let i1_ty = self.context.bool_type();
                let sv = obj_val.into_struct_value();
                // A real Variant instance occupies `{ 0, instance }`: the first
                // word is zero and the second is the object pointer. A raw
                // string `{ len, data }` or a boxed scalar `{ bits, marker }`
                // shares the shape but its second word is not an object, so
                // dereferencing it as a vtable would read string bytes or a
                // marker global. Gate on the shape before loading.
                let head = self
                    .builder
                    .build_extract_value(sv, 0, "is.variant.head")
                    .map_err(|e| format!("is Variant head extract failed: {:?}", e))?
                    .into_int_value();
                let payload = self
                    .builder
                    .build_extract_value(sv, 1, "is.variant.obj")
                    .map_err(|e| format!("is Variant payload extract failed: {:?}", e))?
                    .into_pointer_value();
                let head_zero = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        head,
                        head.get_type().const_zero(),
                        "is.variant.head.zero",
                    )
                    .map_err(|e| format!("is Variant head compare failed: {:?}", e))?;
                let payload_null = self
                    .builder
                    .build_is_null(payload, "is.variant.null")
                    .map_err(|e| format!("is Variant null check failed: {:?}", e))?;
                let marker_bits = self
                    .builder
                    .build_ptr_to_int(self.numeric_box_marker(), self.context.i64_type(), "is.variant.marker")
                    .map_err(|e| format!("is Variant marker bits failed: {:?}", e))?;
                let payload_bits = self
                    .builder
                    .build_ptr_to_int(payload, self.context.i64_type(), "is.variant.bits")
                    .map_err(|e| format!("is Variant payload bits failed: {:?}", e))?;
                let is_marker = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        payload_bits,
                        marker_bits,
                        "is.variant.ismarker",
                    )
                    .map_err(|e| format!("is Variant marker compare failed: {:?}", e))?;
                let not_null = self
                    .builder
                    .build_not(payload_null, "is.variant.notnull")
                    .map_err(|e| format!("is Variant not-null failed: {:?}", e))?;
                let not_marker = self
                    .builder
                    .build_not(is_marker, "is.variant.notmarker")
                    .map_err(|e| format!("is Variant not-marker failed: {:?}", e))?;
                // A small width code marks a boxed float, never an object.
                let (_, width_code) = self.variant_shape_words(payload)?;
                let no_code = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        width_code,
                        self.context.i64_type().const_zero(),
                        "is.variant.nocode",
                    )
                    .map_err(|e| format!("is Variant width compare failed: {:?}", e))?;
                let shaped = self
                    .builder
                    .build_and(head_zero, not_null, "is.variant.shaped")
                    .map_err(|e| format!("is Variant shape and failed: {:?}", e))?;
                let shaped = self
                    .builder
                    .build_and(shaped, not_marker, "is.variant.shaped2")
                    .map_err(|e| format!("is Variant shape and2 failed: {:?}", e))?;
                let shaped = self
                    .builder
                    .build_and(shaped, no_code, "is.variant.shaped3")
                    .map_err(|e| format!("is Variant shape and3 failed: {:?}", e))?;
                let vtable = self
                    .module
                    .get_global("_vtable_Variant")
                    .map(|g| g.as_pointer_value())
                    .or_else(|| {
                        self.class_infos
                            .get("Variant")
                            .and_then(|info| info.vtable_global)
                            .map(|g| g.as_pointer_value())
                    });
                let ctor = self
                    .module
                    .get_function("Variant_new")
                    .map(|f| f.as_global_value().as_pointer_value());
                if vtable.is_none() && ctor.is_none() {
                    return Ok(i1_ty.const_zero().into());
                }
                let current = self
                    .builder
                    .get_insert_block()
                    .ok_or_else(|| "codegen: is Variant outside a function".to_string())?;
                let check = self.context.insert_basic_block_after(current, "is.variant.check");
                let cont = self.context.insert_basic_block_after(check, "is.variant.cont");
                self.builder
                    .build_conditional_branch(shaped, check, cont)
                    .map_err(|e| format!("is Variant branch failed: {:?}", e))?;
                self.builder.position_at_end(check);
                let i8_ptr = self.context.ptr_type(AddressSpace::default());
                let loaded_vt = self
                    .builder
                    .build_load(i8_ptr, payload, "is.variant.vt")
                    .map_err(|e| format!("is Variant vtable load failed: {:?}", e))?
                    .into_pointer_value();
                // The object's own vtable word is what identifies the type;
                // the expected vtable differs by whether Variant's global is
                // available yet (while compiling Variant itself, slot 0 holds
                // the constructor).
                let (actual, expected) = match vtable {
                    Some(vt) => (loaded_vt, vt.const_cast(i8_ptr)),
                    None => {
                        let slot0 = self
                            .builder
                            .build_load(i8_ptr, loaded_vt, "is.variant.ctor")
                            .map_err(|e| format!("is Variant ctor load failed: {:?}", e))?
                            .into_pointer_value();
                        (
                            slot0,
                            ctor.ok_or_else(|| "codegen: Variant constructor missing".to_string())?
                                .const_cast(i8_ptr),
                        )
                    }
                };
                let eq = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::EQ, actual, expected, "is.variant.eq")
                    .map_err(|e| format!("is Variant vtable compare failed: {:?}", e))?;
                self.builder
                    .build_unconditional_branch(cont)
                    .map_err(|e| format!("is Variant branch to cont failed: {:?}", e))?;
                self.builder.position_at_end(cont);
                let phi = self
                    .builder
                    .build_phi(i1_ty, "is.variant")
                    .map_err(|e| format!("is Variant phi failed: {:?}", e))?;
                phi.add_incoming(&[(&i1_ty.const_zero(), current), (&eq, check)]);
                return Ok(phi.as_basic_value());
            }
        }
        if llvm_types::is_primitive_name(type_name)
            || matches!(type_name, "ArrayList" | "HashMap" | "array" | "Result")
        {
            let i1_ty = self.context.bool_type();
            let inferred = self.infer_expr_type(obj);
            if inferred.name() == type_name {
                return Ok(i1_ty.const_int(1, false).into());
            }
            // A Variant slot keeps the dynamic numeric tag in its shape word:
            // the marker means an integer and the small width code names a
            // float width. `int` and `long` are indistinguishable there.
            if inferred.name() == "Variant"
                && matches!(type_name, "int" | "long" | "half" | "float" | "double" | "quad" | "bool")
            {
                let obj_val = self.compile_expr(obj)?;
                if obj_val.is_struct_value() && self.is_string_struct(&obj_val) {
                    let shape = self
                        .builder
                        .build_extract_value(
                            obj_val.into_struct_value(),
                            1,
                            "is.num.shape",
                        )
                        .map_err(|e| format!("is numeric shape extract failed: {:?}", e))?
                        .into_pointer_value();
                    let (is_marker, width_code) = self.variant_shape_words(shape)?;
                    let result = match type_name {
                        "int" | "long" => is_marker,
                        "bool" => self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                width_code,
                                self.context
                                    .i64_type()
                                    .const_int(super::assign::VARIANT_BOOL_CODE, false),
                                "is.bool.code",
                            )
                            .map_err(|e| format!("is bool code compare failed: {:?}", e))?,
                        _ => {
                            let code = match type_name {
                                "half" => 1,
                                "float" => 2,
                                "double" => 3,
                                _ => 4,
                            };
                            self.builder
                                .build_int_compare(
                                    inkwell::IntPredicate::EQ,
                                    width_code,
                                    self.context.i64_type().const_int(code, false),
                                    "is.num.code",
                                )
                                .map_err(|e| format!("is numeric code compare failed: {:?}", e))?
                        }
                    };
                    return Ok(result.into());
                }
            }
            // A Variant slot is `{ i64, ptr }`, the same two-word shape as a
            // string `{ len, data }`. The runtime TV tag is not stored
            // verbatim, so it is recovered from the shape word (word 1):
            //   - the numeric-box marker means int/long (the VM distinguishes
            //     them, this slot cannot: they share one marker),
            //   - a small width code (1..=4) means half/float/double/quad,
            //     and VARIANT_BOOL_CODE means bool,
            //   - a vtable-bearing pointer with a zero length word is a class
            //     instance `{ 0, object }`,
            //   - any other pointer is either a string (points at UTF-8) or a
            //     container (points at a TitrateValue array). A container's
            //     first element word is a valid TV tag (0..=TV_COMPILED_OBJECT)
            //     while UTF-8 text usually is not, so that is the discriminator.
            //
            // shortcut: a string whose first bytes form a TV tag (a first
            // char in the control range 0..=23) is reported false; an int
            // Variant also satisfies `is long` (and vice versa); and an empty
            // container whose zero-length backing store starts with a zero
            // byte is reported as a string. The empty string is handled below
            // by inspecting the first byte, which is the NUL terminator (0) for
            // text but a vtable pointer for an object.
            if inferred.name() == "Variant" && type_name == "string" {
                let obj_val = self.compile_expr(obj)?;
                if obj_val.is_struct_value() && self.is_string_struct(&obj_val) {
                    let sv = obj_val.into_struct_value();
                    let len = self
                        .builder
                        .build_extract_value(sv, 0, "is.string.len")
                        .map_err(|e| format!("is string len extract failed: {:?}", e))?
                        .into_int_value();
                    let data = self
                        .builder
                        .build_extract_value(sv, 1, "is.string.data")
                        .map_err(|e| format!("is string data extract failed: {:?}", e))?
                        .into_pointer_value();
                    let (is_marker, width_code) = self.variant_shape_words(data)?;
                    let i64_ty = self.context.i64_type();
                    let i32_ty = self.context.i32_type();
                    let code_zero = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::EQ,
                            width_code,
                            i64_ty.const_zero(),
                            "is.string.nocode",
                        )
                        .map_err(|e| format!("is string code compare failed: {:?}", e))?;
                    let not_marker = self
                        .builder
                        .build_not(is_marker, "is.string.notmarker")
                        .map_err(|e| format!("is string not-marker failed: {:?}", e))?;
                    // A numeric box (int marker or float/bool width code) is
                    // never a string.
                    let shaped = self
                        .builder
                        .build_and(code_zero, not_marker, "is.string.shaped")
                        .map_err(|e| format!("is string shaped and failed: {:?}", e))?;
                    let data_null = self
                        .builder
                        .build_is_null(data, "is.string.data.null")
                        .map_err(|e| format!("is string data null check failed: {:?}", e))?;
                    let data_nonnull = self
                        .builder
                        .build_not(data_null, "is.string.data.nonnull")
                        .map_err(|e| format!("is string data non-null failed: {:?}", e))?;
                    // Only dereference a real, non-numeric pointer; a null slot
                    // reads through the box marker instead.
                    let deref = self
                        .builder
                        .build_and(data_nonnull, shaped, "is.string.deref")
                        .map_err(|e| format!("is string deref and failed: {:?}", e))?;
                    let safe = self
                        .builder
                        .build_select(deref, data, self.numeric_box_marker(), "is.string.safe")
                        .map_err(|e| format!("is string safe select failed: {:?}", e))?
                        .into_pointer_value();
                    let first_tag = self
                        .builder
                        .build_load(i32_ty, safe, "is.string.first")
                        .map_err(|e| format!("is string first load failed: {:?}", e))?
                        .into_int_value();
                    let is_tag = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::ULE,
                            first_tag,
                            i32_ty.const_int(native_bridge::TV_COMPILED_OBJECT as u64, false),
                            "is.string.istag",
                        )
                        .map_err(|e| format!("is string tag compare failed: {:?}", e))?;
                    let not_tag = self
                        .builder
                        .build_not(is_tag, "is.string.nottag")
                        .map_err(|e| format!("is string not-tag failed: {:?}", e))?;
                    // One byte is always in bounds for both a string buffer and
                    // an object: text starts with its first byte, an object
                    // with its vtable pointer.
                    let first_byte = self
                        .builder
                        .build_load(self.context.i8_type(), safe, "is.string.firstbyte")
                        .map_err(|e| format!("is string first-byte load failed: {:?}", e))?
                        .into_int_value();
                    let first_byte_zero = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::EQ,
                            first_byte,
                            self.context.i8_type().const_zero(),
                            "is.string.firstbyte.zero",
                        )
                        .map_err(|e| format!("is string first-byte compare failed: {:?}", e))?;
                    let len_zero = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::EQ,
                            len,
                            i64_ty.const_zero(),
                            "is.string.len.zero",
                        )
                        .map_err(|e| format!("is string len compare failed: {:?}", e))?;
                    let len_nonzero = self
                        .builder
                        .build_not(len_zero, "is.string.len.nonzero")
                        .map_err(|e| format!("is string len not failed: {:?}", e))?;
                    // Empty-length slot: an empty string is `{ 0, buf }` whose
                    // buffer starts with the NUL terminator; a class instance is
                    // `{ 0, object }` whose first word is a vtable pointer.
                    let empty_candidate = self
                        .builder
                        .build_and(len_zero, data_nonnull, "is.string.empty.candidate")
                        .map_err(|e| format!("is string empty and failed: {:?}", e))?;
                    let empty_candidate = self
                        .builder
                        .build_and(empty_candidate, shaped, "is.string.empty.shaped")
                        .map_err(|e| format!("is string empty shaped and failed: {:?}", e))?;
                    let empty_string = self
                        .builder
                        .build_and(empty_candidate, first_byte_zero, "is.string.empty")
                        .map_err(|e| format!("is string empty final and failed: {:?}", e))?;
                    // Non-empty slot: a string unless its first element word is
                    // a container's TV tag.
                    let nonempty_candidate = self
                        .builder
                        .build_and(len_nonzero, data_nonnull, "is.string.nonempty.candidate")
                        .map_err(|e| format!("is string nonempty and failed: {:?}", e))?;
                    let nonempty_candidate = self
                        .builder
                        .build_and(nonempty_candidate, shaped, "is.string.nonempty.shaped")
                        .map_err(|e| format!("is string nonempty shaped and failed: {:?}", e))?;
                    let nonempty_string = self
                        .builder
                        .build_and(nonempty_candidate, not_tag, "is.string.nonempty")
                        .map_err(|e| format!("is string nonempty final and failed: {:?}", e))?;
                    return Ok(self
                        .builder
                        .build_or(empty_string, nonempty_string, "is.string")
                        .map_err(|e| format!("is string final or failed: {:?}", e))?
                        .into());
                }
            }
            // A `Variant` parameter holding a container is the raw
            // `{ len, ptr }` slot: the VM matches the runtime value, so test
            // the slot shape instead of the (lost) static type. A container
            // has a non-zero length, a real data pointer (not the numeric box
            // marker) and a first element tag that is a scalar-ish TV tag;
            // HashMap bridge values hold pair arrays (TV_ARRAY) and a string's
            // UTF-8 bytes are not a small tag. shortcut: an ArrayList of
            // containers (first element TV_ARRAY) is still reported false, and
            // an ArrayList whose first element is a pair array is reported as
            // a HashMap.
            if matches!(type_name, "ArrayList" | "array" | "HashMap")
                && inferred.name() == "Variant"
            {
                let obj_val = self.compile_expr(obj)?;
                if obj_val.is_struct_value() && self.is_string_struct(&obj_val) {
                    let sv = obj_val.into_struct_value();
                    let len = self
                        .builder
                        .build_extract_value(sv, 0, "is.container.len")
                        .map_err(|e| format!("is container len extract failed: {:?}", e))?
                        .into_int_value();
                    let data = self
                        .builder
                        .build_extract_value(sv, 1, "is.container.data")
                        .map_err(|e| format!("is container data extract failed: {:?}", e))?
                        .into_pointer_value();
                    let marker_bits = self
                        .builder
                        .build_ptr_to_int(self.numeric_box_marker(), len.get_type(), "is.container.marker")
                        .map_err(|e| format!("is container marker bits failed: {:?}", e))?;
                    let data_bits = self
                        .builder
                        .build_ptr_to_int(data, len.get_type(), "is.container.bits")
                        .map_err(|e| format!("is container data bits failed: {:?}", e))?;
                    // The runtime kind tag resolves what the shape heuristic
                    // cannot: class-backed containers carry a handle id in
                    // `len` and a type tag in `data`, array-backed ones a
                    // backing store in `data`. 0 = unknown falls back to shape.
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
                    let i32_ty = self.context.i32_type();
                    let expected = if type_name == "HashMap" { 2 } else { 1 };
                    let kind_match = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::EQ,
                            kind,
                            i32_ty.const_int(expected, false),
                            "is.container.kind.match",
                        )
                        .map_err(|e| format!("is container kind match failed: {:?}", e))?;
                    let kind_known = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::NE,
                            kind,
                            i32_ty.const_zero(),
                            "is.container.kind.known",
                        )
                        .map_err(|e| format!("is container kind known failed: {:?}", e))?;
                    let not_marker = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::NE,
                            data_bits,
                            marker_bits,
                            "is.container.notmarker",
                        )
                        .map_err(|e| format!("is container marker compare failed: {:?}", e))?;
                    // A small width code is a boxed float's shape word, not a
                    // backing-store pointer: never dereference it.
                    let (_, width_code) = self.variant_shape_words(data)?;
                    let no_code = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::EQ,
                            width_code,
                            len.get_type().const_zero(),
                            "is.container.nocode",
                        )
                        .map_err(|e| format!("is container width compare failed: {:?}", e))?;
                    let not_numeric = self
                        .builder
                        .build_and(not_marker, no_code, "is.container.notnumeric")
                        .map_err(|e| format!("is container not-numeric and failed: {:?}", e))?;
                    let nonempty = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::NE,
                            len,
                            len.get_type().const_zero(),
                            "is.container.nonempty",
                        )
                        .map_err(|e| format!("is container len compare failed: {:?}", e))?;
                    let has_data = self
                        .builder
                        .build_is_null(data, "is.container.null")
                        .map_err(|e| format!("is container null check failed: {:?}", e))?;
                    let has_data = self
                        .builder
                        .build_not(has_data, "is.container.hasdata")
                        .map_err(|e| format!("is container not-null failed: {:?}", e))?;
                    let shaped = self
                        .builder
                        .build_and(has_data, nonempty, "is.container.shaped")
                        .map_err(|e| format!("is container shaped and failed: {:?}", e))?;
                    let real_ok = self
                        .builder
                        .build_or(kind_known, shaped, "is.container.real.ok")
                        .map_err(|e| format!("is container real ok or failed: {:?}", e))?;
                    let real = self
                        .builder
                        .build_and(not_numeric, real_ok, "is.container.real.any")
                        .map_err(|e| format!("is container real and failed: {:?}", e))?;
                    // The first element's TitrateValue tag identifies the
                    // backing store: HashMap bridge values hold `[key, value]`
                    // pair arrays (TV_ARRAY) and a string Variant's data is
                    // UTF-8, whose first bytes are not a small tag. Read
                    // through a safe pointer so a null slot never faults.
                    // Read the first element only when the kind is unknown: a
                    // class-backed slot stores a handle id in the pointer word,
                    // and dereferencing it would fault. The shape heuristic is
                    // only consulted when the runtime kind is 0 anyway.
                    let kind_unknown = self
                        .builder
                        .build_not(kind_known, "is.container.kind.unknown")
                        .map_err(|e| format!("is container kind not failed: {:?}", e))?;
                    let deref = self
                        .builder
                        .build_and(has_data, kind_unknown, "is.container.deref")
                        .map_err(|e| format!("is container deref and failed: {:?}", e))?;
                    let deref = self
                        .builder
                        .build_and(deref, no_code, "is.container.deref.safe")
                        .map_err(|e| format!("is container deref safe and failed: {:?}", e))?;
                    let safe = self
                        .builder
                        .build_select(deref, data, self.numeric_box_marker(), "is.container.safe")
                        .map_err(|e| format!("is container safe select failed: {:?}", e))?;
                    let first = self
                        .builder
                        .build_load(self.context.i32_type(), safe.into_pointer_value(), "is.container.first")
                        .map_err(|e| format!("is container first load failed: {:?}", e))?
                        .into_int_value();
                    let shape = if type_name == "HashMap" {
                        self.builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                first,
                                self.context.i32_type().const_int(native_bridge::TV_ARRAY as u64, false),
                                "is.hashmap.pair",
                            )
                            .map_err(|e| format!("is hashmap pair compare failed: {:?}", e))?
                    } else {
                        let not_pair = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::NE,
                                first,
                                self.context.i32_type().const_int(native_bridge::TV_ARRAY as u64, false),
                                "is.container.notpair",
                            )
                            .map_err(|e| format!("is container pair compare failed: {:?}", e))?;
                        let not_tuple = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::NE,
                                first,
                                self.context.i32_type().const_int(native_bridge::TV_TUPLE as u64, false),
                                "is.container.nottuple",
                            )
                            .map_err(|e| format!("is container tuple compare failed: {:?}", e))?;
                        let known = self
                            .builder
                            .build_int_compare(
                                inkwell::IntPredicate::ULE,
                                first,
                                self.context.i32_type().const_int(native_bridge::TV_QUAD as u64, false),
                                "is.container.known",
                            )
                            .map_err(|e| format!("is container tag bound failed: {:?}", e))?;
                        let shape = self
                            .builder
                            .build_and(not_pair, not_tuple, "is.container.shape")
                            .map_err(|e| format!("is container shape and failed: {:?}", e))?;
                        self.builder
                            .build_and(shape, known, "is.container.known.shape")
                            .map_err(|e| format!("is container known and failed: {:?}", e))?
                    };
                    // A known runtime kind is authoritative; only an unknown
                    // kind falls back to the backing-store shape heuristic.
                    let shape_fallback = self
                        .builder
                        .build_and(kind_unknown, shape, "is.container.shape.fallback")
                        .map_err(|e| format!("is container shape fallback failed: {:?}", e))?;
                    let identified = self
                        .builder
                        .build_or(kind_match, shape_fallback, "is.container.identified")
                        .map_err(|e| format!("is container identified or failed: {:?}", e))?;
                    return Ok(self
                        .builder
                        .build_and(real, identified, "is.container")
                        .map_err(|e| format!("is container final and failed: {:?}", e))?
                        .into());
                }
            }
            return Ok(i1_ty.const_int(0, false).into());
        }
        // Enum values are heap pointers, not classes with vtables. The bare
        // `is Enum` name must resolve against the enum declarations.
        if llvm_types::resolve_is_target_name(type_name, self.enum_infos.keys()).is_some() {
            let obj_val = self.compile_expr(obj)?;
            if !obj_val.is_pointer_value() {
                return Ok(self.context.bool_type().const_int(1, false).into());
            }
            let null = self.context.ptr_type(AddressSpace::default()).const_null();
            return self
                .builder
                .build_int_compare(inkwell::IntPredicate::NE, obj_val.into_pointer_value(), null, "is.enum")
                .map_err(|e| format!("build_int_compare is.enum failed: {:?}", e))
                .map(BasicValueEnum::from);
        }
        // Check if it's a class. Generic classes are registered under mangled
        // names (`Optional__int`), so `is Optional` must match EVERY compiled
        // specialization, like the VM's INSTANCE_OF (which compares simple
        // class names with a prefix/suffix rule). Resolving to a single
        // specialization made the answer depend on which mangled name sorted
        // first, so `Optional<int>.equals` compared against the wrong vtable.
        let mut target_vtables: Vec<inkwell::values::PointerValue<'ctx>> = Vec::new();
        for name in self.is_target_class_names(type_name) {
            if let Some(vt) = self
                .class_infos
                .get(&name)
                .and_then(|info| info.vtable_global.as_ref())
                .map(|g| g.as_pointer_value())
            {
                if !target_vtables.contains(&vt) {
                    target_vtables.push(vt);
                }
            }
        }
        // Specializations compiled on demand may not be in `class_infos` yet
        // when this body is emitted, but their vtable globals already exist.
        // Scan them so `is Optional` inside `Optional__int` also matches
        // `Optional__int` itself, not only the first specialization compiled.
        let mut vtable_names: Vec<String> = self
            .module
            .get_globals()
            .filter_map(|g| {
                let name = g.get_name().to_str().ok()?;
                let base = name.strip_prefix("_vtable_")?;
                is_name_match(base, type_name).then(|| base.to_string())
            })
            .collect();
        vtable_names.sort();
        for name in vtable_names {
            if let Some(vt) = self
                .module
                .get_global(&format!("_vtable_{}", name))
                .map(|g| g.as_pointer_value())
            {
                if !target_vtables.contains(&vt) {
                    target_vtables.push(vt);
                }
            }
        }
        // Interface targets: a value is an instance of an interface iff its
        // runtime class implements it. Collect the vtable of every class that
        // implements the interface, directly or transitively (through a
        // superclass or an `Interface extends` chain), and match against those.
        // This mirrors the VM's INSTANCE_OF, which walks the runtime class's
        // expanded interface list.
        if self.interface_infos.contains_key(type_name) {
            let mut impl_names: Vec<String> = self
                .class_infos
                .keys()
                .filter(|name| self.class_implements_interface(name, type_name))
                .cloned()
                .collect();
            impl_names.sort();
            for name in impl_names {
                if let Some(vt) = self
                    .class_infos
                    .get(&name)
                    .and_then(|info| info.vtable_global.as_ref())
                    .map(|g| g.as_pointer_value())
                {
                    if !target_vtables.contains(&vt) {
                        target_vtables.push(vt);
                    }
                }
            }
            // Specializations may only exist as vtable globals.
            let specializations: Vec<String> = self
                .module
                .get_globals()
                .filter_map(|g| {
                    let name = g.get_name().to_str().ok()?;
                    let base = name.strip_prefix("_vtable_")?;
                    self.class_implements_interface(base, type_name)
                        .then(|| base.to_string())
                })
                .collect();
            for name in specializations {
                if let Some(vt) = self
                    .module
                    .get_global(&format!("_vtable_{}", name))
                    .map(|g| g.as_pointer_value())
                {
                    if !target_vtables.contains(&vt) {
                        target_vtables.push(vt);
                    }
                }
            }
        }
        if target_vtables.is_empty() {
            // No compiled class can be the target at runtime, so the check is
            // false. Compile the operand for its side effects.
            self.compile_expr(obj)?;
            return Ok(self.context.bool_type().const_zero().into());
        }
        let obj_val = self.compile_expr(obj)?;
        let obj_ptr = if obj_val.is_pointer_value() {
            obj_val.into_pointer_value()
        } else if obj_val.is_struct_value() {
            // A Variant slot holding a class instance is `{ 0, instance }`.
            // Any other two-word shape (string `{len, data}`, boxed scalar
            // `{bits, marker}`) is not a class instance; select null so the
            // vtable check below never dereferences it.
            let sv = obj_val.into_struct_value();
            if sv.get_type().count_fields() != 2 {
                return Ok(self.context.bool_type().const_zero().into());
            }
            match sv.get_type().get_field_type_at_index(0) {
                // A Variant slot holding a class instance is `{ 0, instance }`.
                // Any other integer-headed two-word shape (string `{len, data}`,
                // boxed scalar `{bits, marker}`) is not a class instance;
                // select null so the vtable check below never dereferences it.
                Some(BasicTypeEnum::IntType(_)) => {
                    let head = self
                        .builder
                        .build_extract_value(sv, 0, "is.class.head")
                        .map_err(|e| format!("is class head extract failed: {:?}", e))?
                        .into_int_value();
                    let payload = self
                        .builder
                        .build_extract_value(sv, 1, "is.class.payload")
                        .map_err(|e| format!("is class payload extract failed: {:?}", e))?
                        .into_pointer_value();
                    let head_zero = self
                        .builder
                        .build_int_compare(
                            inkwell::IntPredicate::EQ,
                            head,
                            head.get_type().const_zero(),
                            "is.class.head.zero",
                        )
                        .map_err(|e| format!("is class head compare failed: {:?}", e))?;
                    let null = self.context.ptr_type(AddressSpace::default()).const_null();
                    self.builder
                        .build_select(head_zero, payload, null, "is.class.obj")
                        .map_err(|e| format!("is class obj select failed: {:?}", e))?
                        .into_pointer_value()
                }
                // An interface/closure fat pointer is `{ object, vtable }`: the
                // object word is the receiver.
                Some(BasicTypeEnum::PointerType(_)) => self
                    .builder
                    .build_extract_value(sv, 0, "is.class.fat.obj")
                    .map_err(|e| format!("is class fat obj extract failed: {:?}", e))?
                    .into_pointer_value(),
                _ => return Ok(self.context.bool_type().const_zero().into()),
            }
        } else {
            // A non-pointer, non-slot value cannot be an instance of a class.
            return Ok(self.context.bool_type().const_zero().into());
        };
        // A null value is never an instance of a class (the VM's INSTANCE_OF
        // only matches real ClassInstance values); loading its "vtable" would
        // dereference address zero.
        if obj_ptr.is_null() {
            return Ok(self.context.bool_type().const_zero().into());
        }
        // OR together the vtable checks for every specialization the target
        // name matches. A runtime null (e.g. `null is Handler`) must not load a
        // vtable from address zero: read through the expected vtable global
        // instead and force each result false.
        let mut combined: Option<inkwell::values::IntValue<'ctx>> = None;
        for expected in target_vtables {
            let is_null = self
                .builder
                .build_is_null(obj_ptr, "is.class.null")
                .map_err(|e| format!("is class null check failed: {:?}", e))?;
            let safe = self
                .builder
                .build_select(is_null, expected, obj_ptr, "is.class.safe")
                .map_err(|e| format!("is class safe select failed: {:?}", e))?
                .into_pointer_value();
            let check = emit_is_check(self.context, &self.builder, safe, expected)?;
            let not_null = self
                .builder
                .build_not(is_null, "is.class.notnull")
                .map_err(|e| format!("is class not-null failed: {:?}", e))?;
            let result = self
                .builder
                .build_and(check.into_int_value(), not_null, "is.class.result")
                .map_err(|e| format!("is class result and failed: {:?}", e))?;
            combined = Some(match combined {
                Some(prev) => self
                    .builder
                    .build_or(prev, result, "is.class.any")
                    .map_err(|e| format!("is class any or failed: {:?}", e))?,
                None => result,
            });
        }
        Ok(match combined {
            Some(value) => value.into(),
            // No candidate had a vtable (e.g. a method-less class): the VM
            // would still match by name, but there is no vtable to compare.
            None => self.context.bool_type().const_zero().into(),
        })
    }

    /// Whether `class_name` implements `iface`, directly or transitively
    /// through an `Interface extends` chain or a superclass that implements it.
    fn class_implements_interface(&self, class_name: &str, iface: &str) -> bool {
        let mut current = Some(self.resolve_class_name(class_name));
        let mut seen = std::collections::HashSet::new();
        while let Some(name) = current {
            if !seen.insert(name.clone()) {
                break;
            }
            if let Some(decl) = self.class_decls.get(&name) {
                if super::vtable::collect_transitive_interfaces(decl, &self.interface_decls)
                    .iter()
                    .any(|n| is_name_match(n, iface) || n == iface)
                {
                    return true;
                }
            }
            let parent_from_info = self
                .class_infos
                .get(&name)
                .and_then(|info| info.parent.clone());
            current = parent_from_info.or_else(|| {
                self.class_decls
                    .get(&name)
                    .and_then(|d| d.parent.as_ref())
                    .map(|t| self.resolve_class_name(t.name()))
            });
        }
        false
    }

    /// Class names a source-level `is <target>` matches, using the same
    /// prefix/suffix/simple-name rule as the VM's INSTANCE_OF. Generic
    /// specializations (`Optional__int`) match their bare base (`Optional`).
    fn is_target_class_names(&self, target: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .class_infos
            .keys()
            .filter(|cn| is_name_match(cn, target))
            .cloned()
            .collect();
        names.sort();
        names
    }

    /// Decode a Variant payload (`bits` + shape word) into a float target.
    /// The shape word carries the numeric identity: the marker means the bits
    /// are an integer, a small width code means the bits are IEEE-754 bits of
    /// that width, and anything else is a legacy untagged box whose bits are
    /// read as a double (the shape a computed `double` Variant keeps).
    fn cast_variant_to_float(
        &self,
        bits: IntValue<'ctx>,
        shape: PointerValue<'ctx>,
        to_ty: inkwell::types::FloatType<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let i64_ty = self.context.i64_type();
        let (is_marker, width_code) = self.variant_shape_words(shape)?;
        let as_int = self
            .builder
            .build_signed_int_to_float(bits, to_ty, "cast.variant.itof")
            .map_err(|e| format!("cast variant int-to-float failed: {:?}", e))?;
        let mut as_float = self.build_unboxed_float(bits, 64, to_ty)?;
        for (code, width, name) in [(1u64, 16u32, "half"), (2, 32, "float"), (3, 64, "double"), (4, 128, "quad")] {
            let candidate = self.build_unboxed_float(bits, width, to_ty)?;
            let matches = self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    width_code,
                    i64_ty.const_int(code, false),
                    &format!("cast.variant.{}.code", name),
                )
                .map_err(|e| format!("cast variant {} code failed: {:?}", name, e))?;
            as_float = self
                .builder
                .build_select(matches, candidate, as_float, &format!("cast.variant.{}.pick", name))
                .map_err(|e| format!("cast variant {} pick failed: {:?}", name, e))?
                .into_float_value();
        }
        let result = self
            .builder
            .build_select(is_marker, as_int, as_float, "cast.variant.num.pick")
            .map_err(|e| format!("cast variant numeric pick failed: {:?}", e))?;
        Ok(result)
    }

    /// Compile an `as` cast expression.
    pub(super) fn compile_cast(
        &mut self,
        obj: &Expr,
        ty: &crate::ast::Type,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let type_name = ty.name();
        // Check if casting to an interface. Route through the shared wrapper
        // so the vtable is built on demand and a null fat pointer is never
        // emitted for a concrete class.
        if self.interface_infos.contains_key(type_name) {
            let obj_val = self.compile_expr(obj)?;
            if !obj_val.is_pointer_value() {
                // A Variant slot holding an object is `{ i64 tag, ptr object }`:
                // the second word is the object pointer. There is no runtime
                // class-to-interface table, so the fat pointer carries the
                // interface's own default vtable: real defaults still dispatch
                // and an unimplemented method aborts with a diagnostic instead
                // of dereferencing null.
                if obj_val.is_struct_value() && self.is_string_struct(&obj_val) {
                    let info = self
                        .interface_infos
                        .get(type_name)
                        .cloned()
                        .expect("checked above");
                    let obj_ptr = self
                        .builder
                        .build_extract_value(obj_val.into_struct_value(), 1, "variant.obj")
                        .map_err(|e| format!("extract variant object failed: {:?}", e))?
                        .into_pointer_value();
                    if obj_ptr.is_null() {
                        return Ok(info.fat_ptr_type.const_zero().into());
                    }
                    let empty = HashMap::new();
                    let vt = create_interface_vtable(
                        self.context,
                        &self.module,
                        type_name,
                        type_name,
                        &info.method_names,
                        &empty,
                        &info.default_methods,
                    )
                    .map(|g| g.as_pointer_value())
                    .unwrap_or_else(|| {
                        self.context.ptr_type(AddressSpace::default()).const_null()
                    });
                    return emit_interface_fat_ptr(
                        self.context,
                        &self.builder,
                        info.fat_ptr_type,
                        obj_ptr,
                        vt,
                    );
                }
                return Err(format!(
                    "codegen: 'as' cast to interface on non-pointer value: {:?}",
                    obj
                ));
            }
            let obj_ptr = obj_val.into_pointer_value();
            let obj_type = self.infer_expr_type(obj);
            let class_name = self
                .mono_mangled_for(&obj_type)
                .unwrap_or_else(|| obj_type.name().to_string());
            return self.wrap_object_ptr_in_interface(obj_ptr, type_name, &class_name);
        }
        // A bool stored in a Variant slot is a `{ i64 bits, ptr tag }` box.
        // The generic struct -> int path would decode the tag word as UTF-8
        // data and dereference it; extract the bit word instead.
        if llvm_types::is_bool(ty) {
            let source_ty = self.infer_expr_type(obj);
            let obj_val = self.compile_expr(obj)?;
            if obj_val.is_struct_value()
                && matches!(source_ty.name(), "Variant" | "unknown")
                && self.is_string_struct(&obj_val)
            {
                if let BasicValueEnum::StructValue(sv) = obj_val {
                    if let Ok(bits) = self.builder.build_extract_value(sv, 0, "cast.variant.bool") {
                        return self.cast_value_to_type(bits, self.context.bool_type().into());
                    }
                }
            }
        }
        // Numeric cast (int -> float, float -> int, int -> int, float -> float).
        // This handles expressions like `(i / 4) as double` where the operand
        // is a primitive numeric value, not a pointer.
        if llvm_types::is_numeric(ty) {
            let obj_val = self.compile_expr(obj)?;
            let target_ty = llvm_types::llvm_type(self.context, ty)?;
            if obj_val.is_pointer_value() {
                // A generic/dynamic value is an opaque pointer. Reinterpret its
                // bits as the requested numeric type so binary ops stay typed.
                let i64_ty = self.context.i64_type();
                let bits = self
                    .builder
                    .build_ptr_to_int(obj_val.into_pointer_value(), i64_ty, "cast.ptr.bits")
                    .map_err(|e| format!("build_ptr_to_int cast failed: {:?}", e))?;
                return self.cast_value_to_type(bits.into(), target_ty);
            }
            // A Variant payload has the same `{ i64, ptr }` shape as a string
            // but field 1 is a shape word (marker / width code / TV data), not
            // UTF-8 data. Decode field 0 by that shape instead of handing the
            // struct to the generic struct cast, which reinterprets an int
            // payload as IEEE bits (`max as double` returned a denormal).
            let source_ty = self.infer_expr_type(obj);
            let source_name = source_ty.name();
            if obj_val.is_struct_value()
                && matches!(source_name, "Variant" | "unknown")
                && self.is_string_struct(&obj_val)
            {
                if let BasicValueEnum::StructValue(sv) = obj_val {
                    let bits = self
                        .builder
                        .build_extract_value(sv, 0, "cast.variant.num")
                        .map_err(|e| format!("cast variant payload failed: {:?}", e))?
                        .into_int_value();
                    if target_ty.is_int_type() {
                        return self.cast_value_to_type(bits.into(), target_ty);
                    }
                    if target_ty.is_float_type() {
                        let shape = self
                            .builder
                            .build_extract_value(sv, 1, "cast.variant.shape")
                            .map_err(|e| format!("cast variant shape failed: {:?}", e))?
                            .into_pointer_value();
                        return self.cast_variant_to_float(bits, shape, target_ty.into_float_type());
                    }
                }
            }
            return self.cast_value_to_type(obj_val, target_ty);
        }
        // Simple class cast: identity.
        let obj_val = self.compile_expr(obj)?;
        if obj_val.is_pointer_value() {
            let obj_ptr = obj_val.into_pointer_value();
            return emit_as_cast(self.context, &self.builder, obj_ptr);
        }
        // int -> int (different widths) or same-width identity cast.
        // This handles cases like `(code as char)` where both source and target
        // are integer types but the target type wasn't recognized as numeric above.
        if obj_val.is_int_value() {
            let target_ty = llvm_types::llvm_type(self.context, ty)?;
            if target_ty.is_int_type() {
                return self.cast_value_to_type(obj_val, target_ty);
            }
        }
        // float -> int or int -> float for non-numeric target types.
        if obj_val.is_float_value() {
            let target_ty = llvm_types::llvm_type(self.context, ty)?;
            if target_ty.is_int_type() {
                return self.cast_value_to_type(obj_val, target_ty);
            }
        }
        if obj_val.is_int_value() {
            let target_ty = llvm_types::llvm_type(self.context, ty)?;
            if target_ty.is_float_type() {
                return self.cast_value_to_type(obj_val, target_ty);
            }
        }
        // As a last resort, if both types are the same, just return the value.
        Ok(obj_val)
    }
}

/// Zero value of an LLVM basic type, used when a field cannot be resolved but
/// the expression still needs a typed value.
fn zero_of_type<'ctx>(ty: BasicTypeEnum<'ctx>) -> BasicValueEnum<'ctx> {
    match ty {
        BasicTypeEnum::IntType(t) => t.const_zero().into(),
        BasicTypeEnum::FloatType(t) => t.const_zero().into(),
        BasicTypeEnum::PointerType(t) => t.const_null().into(),
        BasicTypeEnum::StructType(t) => t.const_zero().into(),
        BasicTypeEnum::ArrayType(t) => t.const_zero().into(),
        BasicTypeEnum::VectorType(t) => t.const_zero().into(),
        BasicTypeEnum::ScalableVectorType(t) => t.const_zero().into(),
    }
}

/// Whether a runtime class name matches an `is <target>` check, using the
/// bytecode VM's INSTANCE_OF rule: a prefix match (covers generic
/// specializations), a module-qualified suffix match, or the simple class name
/// with the generic suffix and module prefix stripped.
fn is_name_match(class_name: &str, target: &str) -> bool {
    fn simple(name: &str) -> &str {
        let base = name.split("__").next().unwrap_or(name);
        base.rsplit('.').next().unwrap_or(base)
    }
    class_name.starts_with(target)
        || class_name
            .strip_suffix(target)
            .is_some_and(|prefix| prefix.ends_with('.'))
        || simple(class_name) == target
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::vtable::ClassInfo;
    use crate::ast::{Declaration, Program};

    fn parse_program(source: &str) -> Program {
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        crate::parser::parse(tokens).expect("parse")
    }

    #[test]
    fn is_variant_false_for_boxed_scalar_payload() {
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "is-variant-scalar");
        let f = backend.module.add_function(
            "check_is_variant",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        let slot_ty = native_bridge::titrate_array_type(&context);
        let slot = backend.builder.build_alloca(slot_ty, "v").expect("alloca");
        let boxed = slot_ty.const_named_struct(&[
            context.i64_type().const_int(5, false).into(),
            backend.numeric_box_marker().into(),
        ]);
        backend.builder.build_store(slot, boxed).expect("store");
        backend.locals.insert(
            "v".to_string(),
            super::super::LocalVar {
                ptr: slot,
                ty: slot_ty.into(),
                full_type: None,
                titrate_type: Some("Variant".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let expr = Expr::Identifier("v".to_string(), crate::ast::Span::unknown());
        let result = backend
            .compile_is(&expr, &crate::ast::Type::simple("Variant"))
            .expect("is check");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            !ir.contains("Variant_hasTag"),
            "raw Variant payload must not be treated as a Variant instance: {}",
            ir
        );
        assert!(
            result.is_int_value()
                && result.into_int_value().get_zero_extended_constant() == Some(0),
            "boxed scalar must report `is Variant == false`: {}",
            ir
        );
    }

    #[test]
    fn is_arraylist_matches_variant_holding_container_slot() {
        // A Variant parameter carrying an ArrayList is the raw `{ len, data }`
        // slot. `value is ArrayList` must inspect the runtime shape, not the
        // lost static type.
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "is-arraylist");
        let f = backend.module.add_function(
            "check_is_arraylist",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        let slot_ty = native_bridge::titrate_array_type(&context);
        let slot = backend.builder.build_alloca(slot_ty, "v").expect("alloca");
        let elem_tag = backend
            .module
            .add_global(context.i32_type(), None, "elem.tag");
        elem_tag.set_initializer(&context.i32_type().const_int(native_bridge::TV_INT as u64, false));
        let container = slot_ty.const_named_struct(&[
            context.i64_type().const_int(1, false).into(),
            elem_tag.as_pointer_value().into(),
        ]);
        backend.builder.build_store(slot, container).expect("store");
        backend.locals.insert(
            "v".to_string(),
            super::super::LocalVar {
                ptr: slot,
                ty: slot_ty.into(),
                full_type: None,
                titrate_type: Some("Variant".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let expr = Expr::Identifier("v".to_string(), crate::ast::Span::unknown());
        backend
            .compile_is(&expr, &crate::ast::Type::simple("ArrayList"))
            .expect("is check");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("is.container"), "missing dynamic container check: {}", ir);
        if let Err(e) = backend.module.verify() { panic!("verify: {}`n{}", e.to_string(), ir); }
    }

    #[test]
    fn variant_payload_cast_to_int_does_not_decode_utf8() {
        // Build the IR for an unknown-typed `{ i64, ptr }` local (a Variant
        // payload from a native array element) cast to int. The cast must
        // extract field 0 directly, never dereference the null tag word.
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "variant-cast");
        let f = backend.module.add_function(
            "check_variant_cast",
            context.void_type().fn_type(&[], false),
            None,
        );
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        let container_ty = native_bridge::titrate_array_type(&context);
        let slot = backend.builder.build_alloca(container_ty, "variant.slot").expect("alloca");
        let zero = container_ty.const_zero();
        backend.builder.build_store(slot, zero).expect("store");
        backend.locals.insert(
            "v".to_string(),
            super::super::LocalVar {
                ptr: slot,
                ty: container_ty.into(),
                full_type: None,
                titrate_type: Some("unknown".to_string()),
                shared: false,
                closure_sig: None,
            },
        );
        let expr = Expr::Identifier("v".to_string(), crate::ast::Span::unknown());
        let result = backend
            .compile_cast(&expr, &crate::ast::Type::simple("int"))
            .expect("cast");
        assert!(result.is_int_value(), "cast must yield an int");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("cast.variant.num"),
            "Variant numeric cast must extract field 0 directly: {}",
            ir
        );
    }

    fn backend_with_inner<'ctx>(
        context: &'ctx inkwell::context::Context,
        program: &Program,
    ) -> LlvmBackend<'ctx> {
        let mut backend = LlvmBackend::new(context, "nested_class");
        backend.declare_natives();
        for decl in &program.declarations {
            if let Declaration::Class(c) = decl {
                backend.class_decls.insert(c.name.clone(), c.clone());
                backend.register_class_skeleton(c).expect("skeleton");
                backend.compile_class_decl(c).expect("class decl");
            }
        }
        backend
    }

    #[test]
    fn new_materializes_missing_vtable_global() {
        // A class whose ClassInfo is still a skeleton (no vtable yet) must
        // still store a real vtable pointer, otherwise every virtual dispatch
        // on the instance dereferences null.
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "new-vtable");
        backend.declare_natives();
        let i8_ptr = context.ptr_type(Default::default());
        let struct_ty = context.struct_type(&[i8_ptr.into(), context.i32_type().into()], false);
        let ctor = backend.module.add_function(
            "Widget_new",
            context.void_type().fn_type(&[i8_ptr.into()], false),
            None,
        );
        backend.class_infos.insert(
            "Widget".to_string(),
            ClassInfo {
                name: "Widget".to_string(),
                struct_type: struct_ty,
                fields: vec![("value".to_string(), context.i32_type().into())],
                method_names: vec!["run".to_string()],
                constructor: Some(ctor),
                vtable_global: None,
                parent: None,
                ifaces: vec![],
            },
        );
        let host = backend
            .module
            .add_function("host", context.void_type().fn_type(&[], false), None);
        backend
            .builder
            .position_at_end(context.append_basic_block(host, "entry"));
        backend
            .compile_new(&Type::simple("Widget"), &[])
            .expect("new Widget");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("_vtable_Widget"), "vtable not materialized: {}", ir);
        assert!(ir.contains("vtable.gep"), "instance must store its vtable: {}", ir);
        if let Err(e) = backend.module.verify() { panic!("verify: {}`n{}", e.to_string(), ir); }
    }

    #[test]
    fn nested_class_new_resolves_qualified_name() {
        let source = r#"
            public class Inner {
                public int value;
                public fn init(v: int) { this.value = v; }
            }
            public fn main(): void {
                let x = new Container.Inner(7);
            }
        "#;
        let program = parse_program(source);
        let context = inkwell::context::Context::create();
        let mut backend = backend_with_inner(&context, &program);
        let main = program
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Function(f) if f.name == "main" => Some(f),
                _ => None,
            })
            .expect("main");
        backend.compile_main(main).expect("qualified new must compile");
        assert!(
            backend.module.print_to_string().to_string().contains("@Inner_new("),
            "qualified new must call the bare class constructor"
        );
    }

    #[test]
    fn nested_class_member_access_resolves() {
        let source = r#"
            public class Inner {
                public int value;
                public fn init(v: int) { this.value = v; }
            }
            public fn main(): void {
                let x: Container.Inner = new Inner(3);
                let v: int = x.value;
            }
        "#;
        let program = parse_program(source);
        let context = inkwell::context::Context::create();
        let mut backend = backend_with_inner(&context, &program);
        let main = program
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Function(f) if f.name == "main" => Some(f),
                _ => None,
            })
            .expect("main");
        backend
            .compile_main(main)
            .expect("member access on a qualified class must compile");
        assert!(
            backend.module.print_to_string().to_string().contains("getelementptr"),
            "field access must emit a GEP into the resolved class struct"
        );
    }

    #[test]
    fn is_check_resolves_enum_and_generic_types() {
        let source = r#"
            enum ParseError { Syntax, Missing }
        "#;
        let program = parse_program(source);
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "is_check");
        backend.declare_natives();
        for decl in &program.declarations {
            if let Declaration::Enum(e) = decl {
                let info = super::super::enum_codegen::compile_enum_decl(&context, &backend.module, e)
                    .expect("enum decl");
                backend.enum_infos.insert(e.name.clone(), info);
            }
        }
        backend.class_infos.insert(
            "Array__int".to_string(),
            ClassInfo {
                name: "Array__int".to_string(),
                struct_type: context.struct_type(&[], false),
                fields: Vec::new(),
                method_names: Vec::new(),
                constructor: None,
                vtable_global: None,
                parent: None,
                ifaces: Vec::new(),
            },
        );

        let probe_ty = context.void_type().fn_type(&[], false);
        let probe = backend.module.add_function("is_probe", probe_ty, None);
        backend.builder.position_at_end(context.append_basic_block(probe, "entry"));
        let null = crate::ast::Expr::Literal(crate::ast::Literal::Null, crate::ast::Span::unknown());

        backend
            .compile_is(&null, &crate::ast::Type::simple("ParseError"))
            .expect("bare enum name must resolve against enum_infos");
        backend
            .compile_is(&null, &crate::ast::Type::simple("Array"))
            .expect("bare generic name must resolve against the mangled class");
    }

    /// A variable annotated with its module's name (`Uuid`) while the module
    /// exports a differently-cased class (`UUID`) must still resolve, but only
    /// when the case-insensitive match is unique.
    #[test]
    fn resolve_class_name_matches_module_name_case_insensitively() {
        let program = parse_program("public class UUID {} public class Widget {}");
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "class_name_case");
        for decl in &program.declarations {
            if let Declaration::Class(c) = decl {
                backend.class_decls.insert(c.name.clone(), c.clone());
            }
        }
        assert_eq!(backend.resolve_class_name("Uuid"), "UUID");
        assert_eq!(backend.resolve_class_name("uuid::Uuid"), "UUID");
        assert_eq!(backend.resolve_class_name("UUID"), "UUID");
        assert_eq!(backend.resolve_class_name("Missing"), "Missing");
    }

    #[test]
    fn subclass_field_candidates_lists_descendants_declaring_the_field() {
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "subclass-field");
        let ptr_ty = context.ptr_type(AddressSpace::default());
        let i32_ty = context.i32_type();
        let base_ty = context.struct_type(&[ptr_ty.into(), i32_ty.into()], false);
        let sub_ty = context.struct_type(&[ptr_ty.into(), i32_ty.into(), i32_ty.into()], false);
        backend.class_infos.insert(
            "Base".to_string(),
            ClassInfo {
                name: "Base".to_string(),
                struct_type: base_ty,
                fields: vec![("x".to_string(), i32_ty.into())],
                method_names: vec![],
                constructor: None,
                vtable_global: None,
                parent: None,
                ifaces: vec![],
            },
        );
        backend.class_infos.insert(
            "Sub".to_string(),
            ClassInfo {
                name: "Sub".to_string(),
                struct_type: sub_ty,
                fields: vec![
                    ("x".to_string(), i32_ty.into()),
                    ("extra".to_string(), i32_ty.into()),
                ],
                method_names: vec![],
                constructor: None,
                vtable_global: None,
                parent: Some("Base".to_string()),
                ifaces: vec![],
            },
        );
        let found = backend.subclass_field_candidates("Base", "extra");
        assert_eq!(found.len(), 1, "the unique subclass declaring the field must be found");
        assert_eq!(found[0].name, "Sub");
        assert!(backend.subclass_field_candidates("Base", "missing").is_empty());
    }
}


