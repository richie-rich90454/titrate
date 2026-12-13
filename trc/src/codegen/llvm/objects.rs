// Object construction, field access, and casts

use super::native_bridge;
use super::types as llvm_types;
use super::vtable::{basic_metadata_to_basic_type, create_interface_vtable, emit_as_cast, emit_field_access, emit_interface_fat_ptr, emit_interface_is_check, emit_is_check, emit_new_allocation};
use super::LlvmBackend;
use crate::ast::{ClassMember, Expr, Type};
use inkwell::AddressSpace;
use inkwell::types::BasicTypeEnum;
use inkwell::values::BasicValueEnum;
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
            if let Some(class_info) = self.class_infos.get(class_name).cloned() {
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

    /// Class info of the unique subclass of `base` that declares `field`.
    /// Used when a base-typed receiver actually holds a subclass instance.
    fn subclass_declaring_field(&self, base: &str, field: &str) -> Option<super::vtable::ClassInfo<'ctx>> {
        let mut found: Option<&super::vtable::ClassInfo<'ctx>> = None;
        for info in self.class_infos.values() {
            if info.name == base || !info.fields.iter().any(|(n, _)| n == field) {
                continue;
            }
            let mut cur = info.parent.clone();
            let mut is_descendant = false;
            while let Some(parent) = cur {
                if parent == base {
                    is_descendant = true;
                    break;
                }
                cur = self.class_infos.get(&parent).and_then(|p| p.parent.clone());
            }
            if !is_descendant {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some(info);
        }
        found.cloned()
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
                && !self.globals.contains_key(obj_name.as_str())
            {
                if let Some(g) = self.globals.get(field) {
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
                        // by `isMultipart()`). The subclass embeds the base
                        // layout, so a field declared there is at a valid
                        // offset whenever the runtime object is that subclass.
                        if let Some(sub_info) = self.subclass_declaring_field(&class_name, field) {
                            eprintln!(
                                "codegen: {}; dispatching field '{}.{}' through subclass '{}'",
                                e, class_name, field, sub_info.name
                            );
                            return emit_field_access(
                                self.context,
                                &self.builder,
                                &sub_info,
                                obj_ptr,
                                field,
                            );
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
                return emit_field_access(self.context, &self.builder, &class_info, obj_ptr, field);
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
        // Check if it's an interface.
        if let Some(iface_info) = self.interface_infos.get(type_name).cloned() {
            let obj_val = self.compile_expr(obj)?;
            if !obj_val.is_struct_value() {
                return Err(format!(
                    "codegen: 'is' check on non-struct (interface) value: {:?}",
                    obj
                ));
            }
            // An interface value is `is Iface` when its vtable matches ANY
            // implementer's vtable for that interface (not just the first
            // one found in the map, which made the check nondeterministic).
            let fat_ptr_type = iface_info.fat_ptr_type;
            let i1_ty = self.context.bool_type();
            let mut combined: Option<inkwell::values::IntValue<'ctx>> = None;
            let vtables: Vec<inkwell::values::PointerValue<'ctx>> = self
                .interface_vtables
                .iter()
                .filter(|((iface_name, _), _)| iface_name == type_name)
                .map(|(_, vt)| vt.as_pointer_value())
                .collect();
            for expected_vt in vtables {
                let check = emit_interface_is_check(
                    self.context,
                    &self.builder,
                    fat_ptr_type,
                    obj_val,
                    expected_vt,
                )?;
                let check = check.into_int_value();
                combined = Some(match combined {
                    Some(prev) => self
                        .builder
                        .build_or(prev, check, "is.iface.any")
                        .map_err(|e| format!("build_or is.iface failed: {:?}", e))?,
                    None => check,
                });
            }
            return Ok(match combined {
                Some(value) => value.into(),
                None => i1_ty.const_int(0, false).into(),
            });
        }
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
                // This check also runs while the Variant class itself is
                // being compiled, before its vtable global and ClassInfo
                // exist. Fall back to the constructor in vtable slot 0,
                // which is already emitted (init is the first member).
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
                let payload = self
                    .builder
                    .build_extract_value(obj_val.into_struct_value(), 1, "is.variant.obj")
                    .map_err(|e| format!("is Variant payload extract failed: {:?}", e))?
                    .into_pointer_value();
                let current = self
                    .builder
                    .get_insert_block()
                    .ok_or_else(|| "codegen: is Variant outside a function".to_string())?;
                let check = self.context.insert_basic_block_after(current, "is.variant.check");
                let cont = self.context.insert_basic_block_after(check, "is.variant.cont");
                let is_null = self
                    .builder
                    .build_is_null(payload, "is.variant.null")
                    .map_err(|e| format!("is Variant null check failed: {:?}", e))?;
                self.builder
                    .build_conditional_branch(is_null, cont, check)
                    .map_err(|e| format!("is Variant branch failed: {:?}", e))?;
                self.builder.position_at_end(check);
                let i8_ptr = self.context.ptr_type(AddressSpace::default());
                let vt_val = self
                    .builder
                    .build_load(i8_ptr, payload, "is.variant.vt")
                    .map_err(|e| format!("is Variant vtable load failed: {:?}", e))?
                    .into_pointer_value();
                let actual = match vtable {
                    Some(vt) => vt,
                    None => {
                        // Load vtable slot 0 (the constructor) for identity.
                        let slot0 = self
                            .builder
                            .build_load(i8_ptr, vt_val, "is.variant.ctor")
                            .map_err(|e| format!("is Variant ctor load failed: {:?}", e))?
                            .into_pointer_value();
                        slot0
                    }
                };
                let expected = match vtable {
                    Some(vt) => vt.const_cast(i8_ptr),
                    None => ctor.ok_or_else(|| "codegen: Variant constructor missing".to_string())?.const_cast(i8_ptr),
                };
                let vt_val = actual;
                let eq = self
                    .builder
                    .build_int_compare(inkwell::IntPredicate::EQ, vt_val, expected, "is.variant.eq")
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
            let matches = self.infer_expr_type(obj).name() == type_name;
            return Ok(i1_ty.const_int(if matches { 1 } else { 0 }, false).into());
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
        // names, so resolve the bare source name against compiled names first.
        let class_name = llvm_types::resolve_is_target_name(type_name, self.class_infos.keys())
            .unwrap_or_else(|| self.resolve_class_name(type_name));
        let class_info = match self.class_infos.get(&class_name).cloned() {
            Some(info) => info,
            None => {
                // The VM's INSTANCE_OF only compares runtime class names, so
                // an unknown target is simply false. Compile the operand for
                // its side effects and return false.
                self.compile_expr(obj)?;
                return Ok(self.context.bool_type().const_zero().into());
            }
        };
        let obj_val = self.compile_expr(obj)?;
        if !obj_val.is_pointer_value() {
            // A non-pointer value cannot be an instance of a user class.
            return Ok(self.context.bool_type().const_zero().into());
        }
        let obj_ptr = obj_val.into_pointer_value();
        // A null value is never an instance of a class (the VM's INSTANCE_OF
        // only matches real ClassInstance values); loading its "vtable" would
        // dereference address zero.
        if obj_ptr.is_null() {
            return Ok(self.context.bool_type().const_zero().into());
        }
        match &class_info.vtable_global {
            Some(vtable_global) => emit_is_check(
                self.context,
                &self.builder,
                obj_ptr,
                vtable_global.as_pointer_value(),
            ),
            None => {
                // Class has no vtable (no methods); return false.
                let i1_ty = self.context.bool_type();
                Ok(i1_ty.const_int(0, false).into())
            }
        }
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
            // but field 1 is a null tag word, not UTF-8 data. Extract field 0
            // directly so `variant_element as long` never dereferences it.
            let source_ty = self.infer_expr_type(obj);
            let source_name = source_ty.name();
            if obj_val.is_struct_value()
                && target_ty.is_int_type()
                && matches!(source_name, "Variant" | "unknown")
                && self.is_string_struct(&obj_val)
            {
                if let BasicValueEnum::StructValue(sv) = obj_val {
                    if let Ok(f0) = self.builder.build_extract_value(sv, 0, "cast.variant.num") {
                        return self.cast_value_to_type(f0, target_ty);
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
    fn base_typed_receiver_dispatches_to_unique_subclass_field() {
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
        let found = backend
            .subclass_declaring_field("Base", "extra")
            .expect("the unique subclass declaring the field must be found");
        assert_eq!(found.name, "Sub");
        assert!(backend.subclass_declaring_field("Base", "missing").is_none());
    }
}

