// Call-argument shaping and dispatch helpers

use super::native_bridge;
use super::types as llvm_types;
use super::vtable::{
    basic_metadata_to_basic_type, build_interface_fat_ptr_type, coerce_call_arg,
    emit_field_slot_ptr, emit_field_store, emit_interface_fat_ptr, ClassInfo,
};
use super::{body_binds_name, stmt_contains_return, MethodBody};
use super::{ClosureSig, ContainerAlias, ContainerListAlias, ContainerSlotKey, LlvmBackend, LocalVar};
use crate::ast::{ClassMember, Expr, Literal, Stmt, Type};
use inkwell::AddressSpace;
use inkwell::module::Linkage;
use inkwell::types::{BasicType, BasicTypeEnum};
use inkwell::values::{BasicValueEnum, FunctionValue, PointerValue};

/// True for a lowered function value: the `{ fn_ptr, capture }` fat pair.
fn is_closure_pair(value: BasicValueEnum<'_>) -> bool {
    match value {
        BasicValueEnum::StructValue(sv) => {
            let st = sv.get_type();
            st.count_fields() == 2
                && st
                    .get_field_type_at_index(0)
                    .is_some_and(|t| t.is_pointer_type())
                && st
                    .get_field_type_at_index(1)
                    .is_some_and(|t| t.is_pointer_type())
        }
        _ => false,
    }
}

impl<'ctx> LlvmBackend<'ctx> {
    /// Container methods that mutate the container and return the updated
    /// value, requiring the codegen to store the result back into the receiver.
    /// True for container types with VM reference semantics (shared when
    /// passed to functions or aliased by `let`): `ArrayList<T>`, `HashMap<K,V>`
    /// and builtin `array<T>`. These lower to an inline `{i64, ptr}` struct;
    /// sharing the caller's slot keeps mutations visible across calls, while
    /// whole-value rebinding detaches to a private copy. Explicit `&T`/`&mut T`
    /// references are already pointers and keep the normal path.
    pub(super) fn is_shared_container_ty(ty: &Type) -> bool {
        match ty {
            Type::Ref(_) | Type::MutRef(_) => false,
            Type::Named { name, .. } => {
                name == "ArrayList" || name == "HashMap" || name == "array"
            }
            Type::Tuple(_) => false,
        }
    }

    /// LLVM type of a user-function parameter: containers pass as an opaque
    /// pointer to the caller's `{i64, ptr}` slot (reference semantics), and
    /// interfaces pass as the `{i8*, i8*}` fat pointer (object + vtable).
    pub(super) fn user_param_llvm_type(
        &self,
        ty: &Type,
    ) -> Result<BasicTypeEnum<'ctx>, String> {
        if Self::is_shared_container_ty(ty) {
            Ok(self.context.ptr_type(AddressSpace::default()).into())
        } else if self.is_interface_ty(ty) {
            Ok(build_interface_fat_ptr_type(self.context).into())
        } else {
            llvm_types::llvm_type(self.context, ty)
        }
    }

    /// LLVM return type of a user function: interfaces return fat pointers
    /// like parameters do. Containers still return the `{i64, ptr}` struct by
    /// value (callers snapshot it; see passthrough transparency).
    pub(super) fn sig_ret_llvm_type(
        &self,
        ty: Option<&Type>,
    ) -> Result<Option<BasicTypeEnum<'ctx>>, String> {
        match ty {
            None => Ok(None),
            Some(t) if llvm_types::is_void(t) => Ok(None),
            Some(t) if self.is_interface_ty(t) => {
                Ok(Some(build_interface_fat_ptr_type(self.context).into()))
            }
            Some(t) => llvm_types::llvm_type(self.context, t).map(Some),
        }
    }

    /// True when `ty` names a declared interface.
    pub(super) fn is_interface_ty(&self, ty: &Type) -> bool {
        match ty {
            Type::Named { name, .. } => self.interface_infos.contains_key(name.as_str()),
            Type::Ref(inner) | Type::MutRef(inner) => self.is_interface_ty(inner),
            Type::Tuple(_) => false,
        }
    }

    /// Wrap a class-instance pointer as an interface fat pointer, using the
    /// vtable for the (interface, class) pair. Class method bodies compile
    /// before the interface-vtable pass, so build a concrete class's pair on
    /// demand rather than emitting a null fat pointer that would crash on the
    /// first interface call.
    pub(super) fn wrap_object_ptr_in_interface(
        &mut self,
        obj_ptr: PointerValue<'ctx>,
        iface: &str,
        class_name: &str,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let fat_ty = self
            .interface_infos
            .get(iface)
            .map(|info| info.fat_ptr_type)
            .ok_or_else(|| format!("codegen: unknown interface '{}'", iface))?;
        let key = (iface.to_string(), class_name.to_string());
        let concrete = self
            .class_decls
            .get(class_name)
            .is_some_and(|d| d.type_params.is_empty());
        if concrete && !self.interface_vtables.contains_key(&key) {
            let decl = self
                .class_decls
                .get(class_name)
                .cloned()
                .ok_or_else(|| format!("codegen: unknown class '{}'", class_name))?;
            let iface_decls = self.interface_decls.clone();
            // Building default clones moves the builder; restore our position.
            let saved_block = self.builder.get_insert_block();
            let built = self.build_interface_vtables_for_class(&decl, &iface_decls);
            if let Some(block) = saved_block {
                self.builder.position_at_end(block);
            }
            built?;
        }
        let vt = match self.interface_vtables.get(&key).copied() {
            Some(vt) => vt,
            None if concrete => {
                return Err(format!(
                    "codegen: class '{}' has no vtable for interface '{}'",
                    class_name, iface
                ));
            }
            None => {
                // Only an uninstantiated generic class lacks a real vtable;
                // its body is never executed. Keep the IR well-formed.
                return Ok(fat_ty.const_zero().into());
            }
        };
        emit_interface_fat_ptr(
            self.context,
            &self.builder,
            fat_ty,
            obj_ptr,
            vt.as_pointer_value(),
        )
    }

    /// Compile-only interface vtable for shared default bodies. These are
    /// emitted before any implementing class exists and are never installed in
    /// a vtable (per-class clones replace them), so null entries are enough to
    /// keep the indirect call well-formed.
    fn placeholder_interface_vtable(
        &mut self,
        iface: &str,
        method_names: &[String],
    ) -> Result<PointerValue<'ctx>, String> {
        let name = format!("_iface_default_vt_{}", iface);
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let len = method_names.len().max(1) as u32;
        let arr_ty = i8_ptr.array_type(len);
        let global = match self.module.get_global(name.as_str()) {
            Some(g) => g,
            None => {
                let g = self.module.add_global(arr_ty, None, &name);
                g.set_linkage(Linkage::Internal);
                g.set_constant(true);
                let entries: Vec<PointerValue<'ctx>> =
                    (0..len).map(|_| i8_ptr.const_null()).collect();
                g.set_initializer(&i8_ptr.const_array(&entries));
                g
            }
        };
        Ok(global.as_pointer_value())
    }

    /// Wrap the raw `this` pointer of an interface default-method body as an
    /// interface fat pointer. A class clone uses its real interface vtable;
    /// the shared body (compiled before classes exist) uses the placeholder.
    pub(super) fn wrap_interface_this_ptr(
        &mut self,
        iface: &str,
        method_names: &[String],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let this_ptr = self.current_this.ok_or_else(|| {
            format!("codegen: 'this' used outside a method in interface '{}'", iface)
        })?;
        let class_name = self.current_class_name.clone().unwrap_or_else(|| iface.to_string());
        let key = (iface.to_string(), class_name.clone());
        if self.interface_vtables.contains_key(&key) {
            return self.wrap_object_ptr_in_interface(this_ptr, iface, &class_name);
        }
        let vt_ptr = self.placeholder_interface_vtable(iface, method_names)?;
        emit_interface_fat_ptr(
            self.context,
            &self.builder,
            build_interface_fat_ptr_type(self.context),
            this_ptr,
            vt_ptr,
        )
    }

    /// Compile an argument expected to have interface type: pass through
    /// values already of that interface, wrap class instances as fat
    /// pointers, and reject anything else with an honest error.
    pub(super) fn wrap_interface_arg(
        &mut self,
        arg: &Expr,
        iface: &str,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let arg_ty = self.infer_expr_type(arg);
        let obj_val = self.compile_expr(arg)?;
        // An already-built interface value is a `{ object, vtable }` fat
        // pointer: pass it through instead of re-wrapping it.
        if let BasicValueEnum::StructValue(sv) = obj_val {
            let st = sv.get_type();
            if st.count_fields() == 2
                && st.get_field_type_at_index(0).is_some_and(|t| t.is_pointer_type())
                && st.get_field_type_at_index(1).is_some_and(|t| t.is_pointer_type())
            {
                return Ok(obj_val);
            }
        }
        if !obj_val.is_pointer_value() {
            return Err(format!(
                "codegen: cannot pass non-object of type '{}' as interface '{}'",
                arg_ty.name(),
                iface
            ));
        }
        // Resolve a generic class to its compiled specialization so its
        // interface vtable exists under that (mangled) name.
        let class_name = self
            .mono_mangled_for(&arg_ty)
            .unwrap_or_else(|| arg_ty.name().to_string());
        self.wrap_object_ptr_in_interface(obj_val.into_pointer_value(), iface, &class_name)
    }

    /// Bind one function/method parameter. Container parameters alias the
    /// caller's slot (the incoming value is already a slot pointer);
    /// interface parameters arrive as fat-pointer structs; all other
    /// parameters copy into a fresh alloca as before.
    pub(super) fn bind_param(
        &mut self,
        name: &str,
        ty: &Type,
        val: BasicValueEnum<'ctx>,
    ) -> Result<(), String> {
        if Self::is_shared_container_ty(ty) {
            let ptr = if val.is_pointer_value() {
                val.into_pointer_value()
            } else {
                // A container may arrive by value (e.g. a string struct
                // mis-typed by inference). Materialize a slot for it.
                let slot = self
                    .builder
                    .build_alloca(val.get_type(), &format!("{}.slot", name))
                    .map_err(|e| format!("build_alloca container slot failed: {:?}", e))?;
                self.builder
                    .build_store(slot, val)
                    .map_err(|e| format!("build_store container slot failed: {:?}", e))?;
                slot
            };
            let struct_ty: BasicTypeEnum<'ctx> =
                native_bridge::titrate_array_type(self.context).into();
            self.locals.insert(
                name.to_string(),
                LocalVar {
                    ptr,
                    ty: struct_ty,
                    full_type: Some(ty.clone()),
                    titrate_type: Some(ty.name().to_string()),
                    shared: true,
                    closure_sig: None,
                },
            );
            return Ok(());
        }
        let mut llvm_ty = self.user_param_llvm_type(ty)?;
        // An erased type parameter lowers to a bare pointer, but the incoming
        // value can still be a `{ fn_ptr, capture }` fat pair. Widening the
        // slot keeps the capture word: storing the pair through a pointer
        // would silently drop the environment. Concrete classes and
        // interfaces keep their declared ABI.
        if llvm_ty.is_pointer_type()
            && is_closure_pair(val)
            && !self.class_decls.contains_key(ty.name())
            && !self.interface_infos.contains_key(ty.name())
        {
            llvm_ty = val.get_type();
        }
        let alloca = self
            .builder
            .build_alloca(llvm_ty, name)
            .map_err(|e| format!("build_alloca param '{}' failed: {:?}", name, e))?;
        // For interface params the incoming value is already the fat struct;
        // for everything else it is the plain value. Either way the alloca
        // type matches user_param_llvm_type, so a direct store is correct.
        // (A raw object pointer here means a caller bypassed argument
        // coercion; storing it would corrupt the slot, so fail loudly.)
        if self.is_interface_ty(ty) && !val.is_struct_value() {
            return Err(format!(
                "codegen: interface param '{}' received a non-fat-pointer value",
                name
            ));
        }
        self.builder
            .build_store(alloca, val)
            .map_err(|e| format!("build_store param '{}' failed: {:?}", name, e))?;
        // A function-typed parameter carries the closure signature in its
        // declared type. Without it, `mapper(x)` inside a generic method is
        // mistaken for a member call and lowered to a typed default.
        let closure_sig = if ty.name() == "fn" && ty.params().len() >= 2 {
            let params = ty.params();
            Some(ClosureSig {
                params: params[..params.len() - 1].to_vec(),
                ret: params[params.len() - 1].clone(),
                returns_param: None,
            })
        } else {
            None
        };
        self.locals.insert(
            name.to_string(),
            LocalVar {
                ptr: alloca,
                ty: llvm_ty,
                full_type: Some(ty.clone()),
                titrate_type: Some(ty.name().to_string()),
                shared: false,
                closure_sig,
            },
        );
        Ok(())
    }

    /// Address of the slot holding a container argument. Calls always
    /// execute (for their side effects); a transparent result then shares
    /// its argument's pure slot, anything else snapshots. Every expression
    /// is compiled at most once.
    pub(super) fn container_slot_ptr(
        &mut self,
        arg: &Expr,
    ) -> Result<PointerValue<'ctx>, String> {
        let struct_ty = native_bridge::titrate_array_type(self.context);
        // Compile calls up front: effects must run whether the result is
        // shared or snapshotted.
        let compiled = if let Expr::Call(..) = arg {
            let v = self.compile_expr(arg)?;
            Some(self.cast_value_to_type(v, struct_ty.into())?)
        } else {
            None
        };
        if let Some(slot) = self.pure_slot_ptr(arg)? {
            return Ok(slot);
        }
        if let Expr::MemberAccess(obj, field, _) = arg {
            if let Some(gep) = self.container_field_slot(obj, field)? {
                return Ok(gep);
            }
        }
        let v = match compiled {
            Some(v) => v,
            None => {
                let v = self.compile_expr(arg)?;
                self.cast_value_to_type(v, struct_ty.into())?
            }
        };
        let tmp = self
            .builder
            .build_alloca(struct_ty, "container.arg.tmp")
            .map_err(|e| format!("build_alloca container.arg.tmp failed: {:?}", e))?;
        self.builder
            .build_store(tmp, v)
            .map_err(|e| format!("build_store container.arg.tmp failed: {:?}", e))?;
        Ok(tmp)
    }

    /// Slot for a container expression resolvable without side effects:
    /// aliased locals, `this` fields (GEP only), and transparent call chains
    /// bottoming out at such slots. Anything else yields `None` (the caller
    /// compiles it normally).
    pub(super) fn pure_slot_ptr(
        &mut self,
        arg: &Expr,
    ) -> Result<Option<PointerValue<'ctx>>, String> {
        let struct_ty = native_bridge::titrate_array_type(self.context);
        match arg {
            Expr::Identifier(name, _) => Ok(self
                .locals
                .get(name.as_str())
                .filter(|local| local.ty == BasicTypeEnum::StructType(struct_ty))
                .map(|local| local.ptr)),
            Expr::MemberAccess(obj, field, _) if matches!(obj.as_ref(), Expr::This(_)) => {
                self.container_field_slot(obj, field)
            }
            // A field of a local object (`h.m`) is also a stable slot: the base
            // is a plain local load with no side effects. Without this, `let m
            // = h.m` snapshots the header and later mutations of `m` are lost.
            Expr::MemberAccess(obj, field, _) if matches!(obj.as_ref(), Expr::Identifier(..)) => {
                self.container_field_slot(obj, field)
            }
            Expr::Call(callee, call_args, _, _) => {
                let mut visited = std::collections::HashSet::new();
                match self.transparent_param_index(callee, call_args, &mut visited) {
                    Some(idx) => match call_args.get(idx) {
                        Some(inner) => self.pure_slot_ptr(inner),
                        None => Ok(None),
                    },
                    None => Ok(None),
                }
            }
            _ => Ok(None),
        }
    }

    /// An index expression that can be re-evaluated without side effects.
    pub(super) fn is_pure_index(expr: &Expr) -> bool {
        matches!(expr, Expr::Identifier(_, _) | Expr::Literal(crate::ast::Literal::Int(_), _))
    }

    /// Element type produced by `container.get(i)`: the value type for a
    /// HashMap, the element type for a list or array.
    pub(super) fn container_index_element_type(&self, obj: &Expr) -> Option<Type> {
        let ty = self.infer_expr_type(obj);
        match ty.name() {
            "HashMap" => ty.params().get(1).cloned(),
            "ArrayList" | "array" => ty.params().first().cloned(),
            _ => self.array_element_type(obj),
        }
    }

    /// Index of the parameter a function/method body provably returns:
    /// the last statement must be `return <expr>` aliasing a parameter, and
    /// no other `return` may exist anywhere else in the body (it would take
    /// precedence on its path). Parameters are immutable, so preceding
    /// statements can only mutate through the shared slot, never reseat it.
    pub(super) fn return_alias_param(
        &self,
        body: &[Stmt],
        params: &[(String, Type)],
        visited: &mut std::collections::HashSet<String>,
    ) -> Option<usize> {
        let (last, rest) = body.split_last()?;
        let ret_expr = match last {
            Stmt::Return(Some(e)) => e,
            _ => return None,
        };
        if rest.iter().any(stmt_contains_return) {
            return None;
        }
        let idx = self.expr_alias_param(ret_expr, params, visited)?;
        // A body-local binding shadowing the parameter name would make the
        // returned name resolve to the wrong slot.
        if body_binds_name(body, &params[idx].0) {
            return None;
        }
        Some(idx)
    }

    /// Index of `params` that a return-position expression provably aliases:
    /// a parameter itself, or a transparent call whose aliased argument
    /// recursively resolves to one.
    pub(super) fn expr_alias_param(
        &self,
        expr: &Expr,
        params: &[(String, Type)],
        visited: &mut std::collections::HashSet<String>,
    ) -> Option<usize> {
        match expr {
            Expr::Identifier(name, _) => params.iter().position(|(n, _)| n == name),
            Expr::Call(callee, call_args, _, _) => {
                let j = self.transparent_param_index(callee, call_args, visited)?;
                self.expr_alias_param(call_args.get(j)?, params, visited)
            }
            _ => None,
        }
    }

    /// Index of the call argument whose live slot a call's result provably
    /// aliases (`None` when unprovable — the caller snapshots instead):
    /// - same-scope closures whose body passes a parameter through;
    /// - top-level functions with passthrough bodies (transitively);
    /// - direct, un-overridden methods with passthrough bodies (interface
    ///   receivers are vetoed: implementations vary).
    ///
    /// Walkers below are exhaustive over `Stmt`/`Expr` (no wildcards), so
    /// future AST additions fail compilation here instead of silently
    /// weakening the analysis.
    pub(super) fn transparent_param_index(
        &self,
        callee: &Expr,
        _call_args: &[Expr],
        visited: &mut std::collections::HashSet<String>,
    ) -> Option<usize> {
        match callee {
            Expr::Identifier(name, _) => {
                // Same-scope closure passthrough (leaf: no deeper analysis).
                if let Some(local) = self.locals.get(name.as_str()) {
                    if let Some(sig) = local.closure_sig.as_ref() {
                        return sig.returns_param;
                    }
                }
                // Top-level function passthrough (possibly transitive).
                if !visited.insert(format!("fn:{}", name)) {
                    return None;
                }
                let decl = self.function_decls.get(name.as_str())?;
                let param_names: Vec<(String, Type)> = decl
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), p.typ.clone()))
                    .collect();
                self.return_alias_param(&decl.body, &param_names, visited)
            }
            Expr::MemberAccess(obj, method, _) => {
                let obj_ty = self.infer_expr_type(obj);
                if self.is_interface_ty(&obj_ty) {
                    return None;
                }
                let class_name = obj_ty.name().to_string();
                let (owner, body, params) = self.find_method_body(&class_name, method)?;
                if self.method_overridden(&owner, method) {
                    return None;
                }
                if !visited.insert(format!("m:{}:{}", owner, method)) {
                    return None;
                }
                self.return_alias_param(&body, &params, visited)
            }
            _ => None,
        }
    }

    /// Locate a method's (owner class, body, params), walking the parent
    /// chain like virtual dispatch. Returns `None` when unresolvable.
    pub(super) fn find_method_body(
        &self,
        class_name: &str,
        method: &str,
    ) -> Option<MethodBody> {
        let mut current = Some(class_name.to_string());
        let mut visited = std::collections::HashSet::new();
        while let Some(name) = current {
            if !visited.insert(name.clone()) {
                break;
            }
            if let Some(decl) = self.class_decls.get(&name) {
                for member in &decl.members {
                    let m = match member {
                        ClassMember::Method(m) => m,
                        ClassMember::Constructor(m) => m,
                        _ => continue,
                    };
                    if m.name == method
                        || (method == "init" && matches!(member, ClassMember::Constructor(_)))
                    {
                        return Some((
                            name.clone(),
                            m.body.clone(),
                            m.params
                                .iter()
                                .map(|p| (p.name.clone(), p.typ.clone()))
                                .collect(),
                        ));
                    }
                }
                current = decl.parent.as_ref().map(|t| t.name().to_string());
            } else {
                break;
            }
        }
        None
    }

    /// True when `child` is a strict subclass of `ancestor`, walking the
    /// recorded parent chain with a cycle guard.
    pub(super) fn is_subclass_of(&self, child: &str, ancestor: &str) -> bool {
        let mut current = self
            .class_infos
            .get(child)
            .and_then(|info| info.parent.clone());
        let mut guard = 0usize;
        while let Some(name) = current {
            if name == ancestor {
                return true;
            }
            guard += 1;
            if guard > 64 {
                break;
            }
            current = self
                .class_infos
                .get(&name)
                .and_then(|info| info.parent.clone());
        }
        false
    }

    /// True when some class other than `owner` (a strict subclass of it, or
    /// an unrelated class that could still flow in — conservatively, any
    /// other class) defines `method`. Conservative: any other definition
    /// anywhere vetoes transparency, since dynamic dispatch could run it.
    pub(super) fn method_overridden(&self, owner: &str, method: &str) -> bool {
        for (class_name, decl) in &self.class_decls {
            if class_name == owner {
                continue;
            }
            for member in &decl.members {
                match member {
                    ClassMember::Method(m) | ClassMember::Constructor(m)
                        if m.name == method =>
                    {
                        return true;
                    }
                    _ => {}
                }
            }
        }
        false
    }

    /// Address of a container-typed field slot, or `None` when the receiver
    /// is not a resolvable object slot (caller falls back to a snapshot).
    pub(super) fn container_field_slot(
        &mut self,
        obj: &Expr,
        field: &str,
    ) -> Result<Option<PointerValue<'ctx>>, String> {
        let (base_ptr, class_name) = if let Expr::This(_) = obj {
            match (self.current_this, &self.current_class_name) {
                (Some(this_ptr), Some(class_name)) => (this_ptr, class_name.clone()),
                _ => return Ok(None),
            }
        } else {
            let base_val = self.compile_expr(obj)?;
            if !base_val.is_pointer_value() {
                return Ok(None);
            }
            let base_ty = self.infer_expr_type(obj);
            (base_val.into_pointer_value(), self.resolve_class_name(base_ty.name()))
        };
        let class_info = match self.class_infos.get(&class_name).cloned() {
            Some(info) => info,
            None => return Ok(None),
        };
        let field_ty = class_info
            .fields
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, ty)| *ty);
        let struct_ty: BasicTypeEnum<'ctx> =
            native_bridge::titrate_array_type(self.context).into();
        if field_ty != Some(struct_ty) {
            return Ok(None);
        }
        emit_field_slot_ptr(
            self.context,
            &self.builder,
            &class_info,
            base_ptr,
            field,
        )
        .map(Option::Some)
    }

    /// Coerce one argument for a user-function call. When the callee's LLVM
    /// parameter is a pointer and the argument is a shared container, pass
    /// the caller's slot (reference semantics). Otherwise keep the existing
    /// by-value plus cast behavior. `param_llvm` is `None` when the callee
    /// signature is unknown.
    /// Resolve a user function by name and call arity, so overloads with
    /// different parameter counts reach their own LLVM functions.
    pub(super) fn resolve_user_fn(
        &self,
        name: &str,
        argc: usize,
    ) -> Option<inkwell::values::FunctionValue<'ctx>> {
        self.fn_overloads
            .get(&(name.to_string(), argc))
            .copied()
            .or_else(|| {
                // A bare name can collide with a mangled class method whose
                // arity differs (e.g. native `File_seek` vs `File.seek`).
                // Never resolve a function with the wrong arity.
                self.functions
                    .get(name)
                    .copied()
                    .filter(|f| f.get_type().get_param_types().len() == argc)
            })
    }

    /// Declared parameter types of a specific overload (by call arity).
    pub(super) fn fn_decl_param_types_arity(
        &self,
        name: &str,
        argc: usize,
    ) -> Option<Vec<Type>> {
        self.fn_decl_overloads
            .get(&(name.to_string(), argc))
            .or_else(|| self.function_decls.get(name))
            .map(|d| d.params.iter().map(|p| p.typ.clone()).collect())
    }

    /// Type-name key for an overload, used to separate functions that share a
    /// name and arity but differ in parameter types (`Integer.max` vs
    /// `Math.max`).
    pub(super) fn fn_type_key(params: &[Type]) -> Vec<String> {
        params.iter().map(|p| p.name().to_string()).collect()
    }

    /// Resolve a function whose declared parameter types match the given
    /// inferred argument types exactly.
    pub(super) fn resolve_user_fn_typed(
        &self,
        name: &str,
        arg_types: &[Type],
    ) -> Option<inkwell::values::FunctionValue<'ctx>> {
        // While dispatching `Module.fn(...)`, prefer the function declared in
        // that module. Otherwise same-signature overloads from other modules
        // (e.g. Json.load vs DataFile.load) can win by insertion order.
        if let Some(module) = &self.call_module_hint {
            let key = (
                module.clone(),
                name.to_string(),
                Self::fn_type_key(arg_types),
            );
            if let Some(f) = self.module_fn_typed.get(&key) {
                return Some(*f);
            }
        }
        let key = Self::fn_type_key(arg_types);
        self.fn_typed.get(&(name.to_string(), key)).copied()
    }

    /// Declared return type of a module-qualified user function, recovered by
    /// mapping the resolved LLVM symbol back to its source declaration.
    pub(super) fn module_fn_return_type(
        &self,
        module: &str,
        name: &str,
        arg_types: &[Type],
    ) -> Option<Type> {
        let key = (
            module.to_string(),
            name.to_string(),
            Self::fn_type_key(arg_types),
        );
        let fv = self.module_fn_typed.get(&key)?;
        let sym = fv.get_name().to_str().ok()?;
        self.fn_decl_symbols
            .iter()
            .find(|(_, s)| s == sym)
            .and_then(|(d, _)| d.return_type.clone())
    }

    /// Declared parameter types for an exact type match.
    pub(super) fn fn_decl_param_types_typed(
        &self,
        name: &str,
        arg_types: &[Type],
    ) -> Option<Vec<Type>> {
        let key = Self::fn_type_key(arg_types);
        self.fn_decl_typed
            .get(&(name.to_string(), key))
            .map(|d| d.params.iter().map(|p| p.typ.clone()).collect())
    }

    /// Box a native-call argument whose declared Titrate type is `Variant`
    /// (a two-word `{i64, ptr}` slot) but whose compiled LLVM value is still a
    /// scalar. `as Variant` casts and erased generics can leave the scalar
    /// unwrapped; native marshalling and argument validation both require the
    /// declared shape.
    pub(super) fn coerce_native_arg_value(
        &self,
        val: BasicValueEnum<'ctx>,
        ty: &Type,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        if ty.name() != "Variant" || !(val.is_int_value() || val.is_float_value()) {
            return Ok(val);
        }
        let target = llvm_types::llvm_type(self.context, ty)?;
        self.cast_value_to_type(val, target)
    }

    /// Whether a char argument lands in a string parameter. The declared type
    /// is authoritative when it says string; a scalar declaration that
    /// disagrees with a `{ i64, ptr }` LLVM slot is an overload-resolution
    /// mismatch, and the slot the callee actually reads is a string. Variant
    /// and containers are excluded: they legitimately hold boxed chars.
    fn char_targets_string(ty: &Type, param_llvm: Option<BasicTypeEnum<'ctx>>) -> bool {
        if ty.name() == "string" {
            return true;
        }
        if ty.name() == "Variant" || Self::is_shared_container_ty(ty) {
            return false;
        }
        matches!(param_llvm, Some(BasicTypeEnum::StructType(st))
            if st.count_fields() == 2
                && st.get_field_type_at_index(0).is_some_and(|t| t.is_int_type())
                && st.get_field_type_at_index(1).is_some_and(|t| t.is_pointer_type()))
    }

    pub(super) fn coerce_user_call_arg(
        &mut self,
        arg: &Expr,
        param_ty: Option<&Type>,
        param_llvm: Option<BasicTypeEnum<'ctx>>,
    ) -> Result<inkwell::values::BasicMetadataValueEnum<'ctx>, String> {
        let arg_ty = self.infer_expr_type(arg);
        let arg_is_container = Self::is_shared_container_ty(&arg_ty);
        if let Some(ty) = param_ty {
            // Declared container params (and `&Container` refs, which alias by
            // nature) share the caller's slot; interface params wrap class
            // instances as fat pointers; anything else keeps by-value.
            let by_ref = Self::is_shared_container_ty(ty)
                || matches!(ty, Type::Ref(inner) | Type::MutRef(inner)
                    if Self::is_shared_container_ty(inner));
            if by_ref && arg_is_container {
                return Ok(self.container_slot_ptr(arg)?.into());
            }
            if by_ref && matches!(arg, Expr::Literal(Literal::Null, _)) {
                // A null literal passed to a by-reference container parameter
                // must decay to a slot holding a zeroed container, never a raw
                // null pointer: the callee loads `{ i64, ptr }` from that slot
                // and dereferencing address zero faults.
                if Self::is_shared_container_ty(ty) {
                    // The callee reads a full `{ i64, ptr }` container from the
                    // slot, so the slot must be that wide. An 8-byte pointer
                    // slot leaves the callee reading the pointer's neighbour as
                    // the payload word (a non-null garbage pointer).
                    let struct_ty = native_bridge::titrate_array_type(self.context);
                    let slot = self
                        .builder
                        .build_alloca(struct_ty, "null.container.slot")
                        .map_err(|e| {
                            format!("build_alloca null container slot failed: {:?}", e)
                        })?;
                    self.builder
                        .build_store(slot, struct_ty.const_zero())
                        .map_err(|e| {
                            format!("build_store null container slot failed: {:?}", e)
                        })?;
                    return Ok(slot.into());
                }
                let llvm_ty = self.user_param_llvm_type(ty)?;
                let slot = self
                    .builder
                    .build_alloca(llvm_ty, "null.container.slot")
                    .map_err(|e| format!("build_alloca null container slot failed: {:?}", e))?;
                let zero: inkwell::values::BasicValueEnum<'ctx> = match llvm_ty {
                    BasicTypeEnum::StructType(st) => st.const_zero().into(),
                    BasicTypeEnum::IntType(it) => it.const_zero().into(),
                    BasicTypeEnum::PointerType(pt) => pt.const_null().into(),
                    _ => self.context.i32_type().const_zero().into(),
                };
                self.builder
                    .build_store(slot, zero)
                    .map_err(|e| format!("build_store null container slot failed: {:?}", e))?;
                return Ok(slot.into());
            }
            if self.is_interface_ty(ty) {
                return Ok(self.wrap_interface_arg(arg, ty.name())?.into());
            }
            let container_kind = if ty.name() == "Variant" {
                match self.infer_expr_type(arg).name() {
                    "ArrayList" => Some(1u64),
                    "HashMap" => Some(2u64),
                    _ => None,
                }
            } else {
                None
            };
            let v = self.compile_expr(arg)?;
            // A char is an i32 code point. When the callee's parameter is a
            // string, build the one-character string instead of boxing the
            // code point as a numeric Variant: the VM marshals Value::Char to
            // a string, so indexOf/charAt must see the actual character.
            // `param_ty` can name a scalar overload while the resolved callee
            // takes a string, so the LLVM signature counts too.
            if arg_ty.name() == "char" && Self::char_targets_string(ty, param_llvm) {
                return Ok(self.char_code_to_string_value(v)?.into());
            }
            // The resolved callee signature is authoritative for the ABI: a
            // generic parameter specialized to a function type is the fat
            // pair even when this call site still names the erased type
            // parameter (a bare pointer). Preferring the pointer there would
            // truncate the closure to its trampoline word.
            let mut llvm_ty = self.user_param_llvm_type(ty)?;
            if let Some(p) = param_llvm {
                if llvm_ty.is_pointer_type() && p.is_struct_type() && is_closure_pair(v) {
                    llvm_ty = p;
                }
            }
            let v = if v.get_type() != llvm_ty {
                self.cast_value_to_type(v, llvm_ty)?
            } else {
                v
            };
            // A container passed into a Variant parameter is erased to a bare
            // `{ len, ptr }` copy, so a callee's `is ArrayList`/`is HashMap`
            // would have to guess from the slot shape (a list of containers
            // looks exactly like a map). Record the statically known kind under
            // the backing-store pointer before the call.
            if let (Some(kind), BasicValueEnum::StructValue(sv)) = (container_kind, v) {
                if sv.get_type().count_fields() == 2 {
                    let data = self
                        .builder
                        .build_extract_value(sv, 1, "tag.container.data")
                        .map_err(|e| format!("tag container data extract failed: {:?}", e))?
                        .into_pointer_value();
                    let i64_ty = self.context.i64_type();
                    let bits = self
                        .builder
                        .build_ptr_to_int(data, i64_ty, "tag.container.bits")
                        .map_err(|e| format!("tag container bits failed: {:?}", e))?;
                    let tv_kind = native_bridge::marshal_to_titrate(
                        self.context,
                        &self.builder,
                        i64_ty.const_int(kind, false).into(),
                        &Type::simple("long"),
                    )?;
                    let tv_word = native_bridge::marshal_to_titrate(
                        self.context,
                        &self.builder,
                        bits.into(),
                        &Type::simple("long"),
                    )?;
                    native_bridge::emit_native_call_tv(
                        self.context,
                        &self.builder,
                        &self.module,
                        "Container_tag",
                        &[tv_kind, tv_word],
                    )?;
                }
            }
            return Ok(v.into());
        }
        // Unknown declaration: keep the legacy LLVM-signature behavior.
        if let Some(pty) = param_llvm {
            if pty.is_pointer_type() && arg_is_container {
                return Ok(self.container_slot_ptr(arg)?.into());
            }
            let v = self.compile_expr(arg)?;
            let v = if v.get_type() != pty {
                self.cast_value_to_type(v, pty)?
            } else {
                v
            };
            return Ok(v.into());
        }
        Ok(self.compile_expr(arg)?.into())
    }

    /// Invoke a closure value held by a local through its recorded signature.
    /// Container arguments share the caller's slot (the trampoline binds them
    /// by reference, like user functions). Arity mismatches are honest
    /// errors: the indirect call type must match the trampoline exactly.
    pub(super) fn compile_closure_call(
        &mut self,
        local: &LocalVar<'ctx>,
        sig: &ClosureSig,
        args: &[Expr],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        if args.len() != sig.params.len() {
            return Err(format!(
                "codegen: closure expects {} argument(s), got {}",
                sig.params.len(),
                args.len()
            ));
        }
        if !local.ty.is_struct_type() {
            return Err("codegen: closure local does not hold a closure struct".to_string());
        }
        let sv = self
            .builder
            .build_load(local.ty, local.ptr, "closure.val")
            .map_err(|e| format!("build_load closure failed: {:?}", e))?
            .into_struct_value();
        let fn_i8 = self
            .builder
            .build_extract_value(sv, 0, "closure.fn")
            .map_err(|e| format!("extract closure.fn failed: {:?}", e))?
            .into_pointer_value();
        let capture = self
            .builder
            .build_extract_value(sv, 1, "closure.capture")
            .map_err(|e| format!("extract closure.capture failed: {:?}", e))?
            .into_pointer_value();
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let mut param_tys: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
        param_tys.push(i8_ptr.into());
        for p in &sig.params {
            param_tys.push(self.user_param_llvm_type(p)?.into());
        }
        // A method-level generic return (`U`) has no concrete LLVM type in a
        // specialized class. Emitting a pointer call for a closure that really
        // returns a scalar breaks the ABI and faults; use the widest scalar
        // instead so the call is harmless and the value can be narrowed later.
        let ret_ty = if super::fn_sig_has_type_param(&sig.ret) {
            Some(self.context.i64_type().into())
        } else {
            self.sig_ret_llvm_type(Some(&sig.ret))?
        };
        let fn_ty = match ret_ty {
            Some(ret) => ret.fn_type(&param_tys, false),
            None => self.context.void_type().fn_type(&param_tys, false),
        };
        let callee = self
            .builder
            .build_bit_cast(fn_i8, self.context.ptr_type(AddressSpace::default()), "closure.callee")
            .map_err(|e| format!("bit_cast closure.callee failed: {:?}", e))?
            .into_pointer_value();
        let mut call_args: Vec<inkwell::values::BasicMetadataValueEnum<'ctx>> = Vec::new();
        call_args.push(capture.into());
        for (i, arg) in args.iter().enumerate() {
            call_args.push(self.coerce_user_call_arg(arg, sig.params.get(i), None)?);
        }
        let call = self
            .builder
            .build_indirect_call(fn_ty, callee, &call_args, "closure.call")
            .map_err(|e| format!("build_indirect_call closure failed: {:?}", e))?;
        if ret_ty.is_some() {
            match call.try_as_basic_value() {
                inkwell::values::ValueKind::Basic(v) => Ok(v),
                _ => Err("closure did not return a value".to_string()),
            }
        } else {
            Ok(self.context.i32_type().const_int(0, false).into())
        }
    }

    /// Call a closure produced by an arbitrary expression (`f().g()`,
    /// `list[i]()`): evaluate the callee once to a closure value, then
    /// indirect-call through its fn pointer with the captured environment as
    /// the first argument. Returns `None` when the callee is not a closure, so
    /// the caller can report its own unresolved-target error.
    pub(super) fn try_compile_dynamic_closure_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
    ) -> Result<Option<BasicValueEnum<'ctx>>, String> {
        let callee_ty = self.infer_expr_type(callee);
        if callee_ty.name() != "fn" {
            return Ok(None);
        }
        let val = self.compile_expr(callee)?;
        let BasicValueEnum::StructValue(sv) = val else {
            return Ok(None);
        };
        if sv.get_type().count_fields() != 2 {
            return Ok(None);
        }
        let fn_i8 = self
            .builder
            .build_extract_value(sv, 0, "dynclos.fn")
            .map_err(|e| format!("extract dynamic closure.fn failed: {:?}", e))?;
        // A closure stored in a container arrives as `{i64, ptr}` (the
        // TitrateValue payload shape): the fn pointer is carried as an i64
        // bit pattern. A direct closure value is `{ptr, ptr}`.
        let fn_i8 = if fn_i8.is_int_value() {
            self.builder
                .build_int_to_ptr(
                    fn_i8.into_int_value(),
                    self.context.ptr_type(AddressSpace::default()),
                    "dynclos.fn.ptr",
                )
                .map_err(|e| format!("inttoptr dynamic closure.fn failed: {:?}", e))?
        } else {
            fn_i8.into_pointer_value()
        };
        let capture = match self
            .builder
            .build_extract_value(sv, 1, "dynclos.capture")
            .map_err(|e| format!("extract dynamic closure.capture failed: {:?}", e))?
        {
            BasicValueEnum::PointerValue(p) => p,
            _ => self.context.ptr_type(AddressSpace::default()).const_null(),
        };
        let params = callee_ty.params();
        let declared_params: Vec<Type> = params[..params.len().saturating_sub(1)].to_vec();
        let ret = params.last().cloned();
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let mut param_tys: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
        param_tys.push(i8_ptr.into());
        let mut call_args: Vec<inkwell::values::BasicMetadataValueEnum<'ctx>> = Vec::new();
        call_args.push(capture.into());
        for (i, arg) in args.iter().enumerate() {
            let coerced = self.coerce_user_call_arg(arg, declared_params.get(i), None)?;
            param_tys.push(match coerced {
                inkwell::values::BasicMetadataValueEnum::ArrayValue(v) => v.get_type().into(),
                inkwell::values::BasicMetadataValueEnum::IntValue(v) => v.get_type().into(),
                inkwell::values::BasicMetadataValueEnum::FloatValue(v) => v.get_type().into(),
                inkwell::values::BasicMetadataValueEnum::PointerValue(v) => v.get_type().into(),
                inkwell::values::BasicMetadataValueEnum::StructValue(v) => v.get_type().into(),
                inkwell::values::BasicMetadataValueEnum::VectorValue(v) => v.get_type().into(),
                inkwell::values::BasicMetadataValueEnum::ScalableVectorValue(_) => {
                    return Err("codegen: scalable vector cannot be a call argument".to_string())
                }
                inkwell::values::BasicMetadataValueEnum::MetadataValue(_) => {
                    return Err("codegen: metadata cannot be a call argument".to_string())
                }
            });
            call_args.push(coerced);
        }
        let ret_ty = match &ret {
            Some(t) if super::fn_sig_has_type_param(t) => Some(self.context.i64_type().into()),
            Some(t) => self.sig_ret_llvm_type(Some(t))?,
            None => None,
        };
        let fn_ty = match ret_ty {
            Some(r) => r.fn_type(&param_tys, false),
            None => self.context.void_type().fn_type(&param_tys, false),
        };
        let callee_ptr = self
            .builder
            .build_bit_cast(fn_i8, i8_ptr, "dynclos.callee")
            .map_err(|e| format!("bit_cast dynamic closure callee failed: {:?}", e))?
            .into_pointer_value();
        let call = self
            .builder
            .build_indirect_call(fn_ty, callee_ptr, &call_args, "dynclos.call")
            .map_err(|e| format!("build_indirect_call dynamic closure failed: {:?}", e))?;
        if ret_ty.is_some() {
            match call.try_as_basic_value() {
                inkwell::values::ValueKind::Basic(v) => Ok(Some(v)),
                _ => Err("dynamic closure did not return a value".to_string()),
            }
        } else {
            Ok(Some(self.context.i32_type().const_int(0, false).into()))
        }
    }

    /// LLVM symbol for an overload of `base`. The first overload keeps the
    /// bare name; later ones are suffixed by arity (`__aN`) when the arity
    /// differs, or by the sanitized LLVM signature (`__t...`) when only the
    /// parameter types differ. Shared by predeclaration, definition, and call
    /// resolution so they cannot disagree.
    pub(super) fn overload_symbol<'c>(
        module: &inkwell::module::Module<'c>,
        base: &str,
        arity: usize,
        fn_type: inkwell::types::FunctionType<'c>,
    ) -> String {
        match module.get_function(base) {
            Some(existing) if existing.get_type().get_param_types().len() != arity => {
                format!("{}__a{}", base, arity)
            }
            Some(existing)
                if existing.get_type().print_to_string().to_string()
                    != fn_type.print_to_string().to_string() =>
            {
                let sig: String = fn_type
                    .get_param_types()
                    .iter()
                    .map(|t| t.print_to_string().to_string())
                    .collect::<Vec<_>>()
                    .join("_");
                let sanitized: String = sig
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                format!("{}__t{}", base, sanitized)
            }
            _ => base.to_string(),
        }
    }

    /// Declared parameter types of `class_name.method` (walking the parent
    /// chain like virtual dispatch), or `None` when unresolvable. Used to
    /// shape calls whose callee LLVM signature alone cannot distinguish
    /// container slots from plain values or objects from fat pointers.
    pub(super) fn method_decl_params(&self, class_name: &str, method: &str) -> Option<Vec<Type>> {        let mut current = Some(class_name.to_string());
        let mut visited = std::collections::HashSet::new();
        while let Some(name) = current {
            if !visited.insert(name.clone()) {
                break;
            }
            if let Some(decl) = self.class_decls.get(&name) {
                for member in &decl.members {
                    let m = match member {
                        ClassMember::Method(m) => m,
                        ClassMember::Constructor(m) => m,
                        _ => continue,
                    };
                    if m.name == method || (method == "init" && matches!(member, ClassMember::Constructor(_))) {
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
            } else {
                break;
            }
        }
        None
    }

    /// Build arguments for a method/constructor call whose first LLVM
    /// parameter is `this`. With declared Titrate parameter types, container
    /// arguments share the caller's slot and interface arguments wrap as fat
    /// pointers; without them, keep the legacy LLVM-pointer heuristic. Either
    /// way every argument is reshaped to the callee's exact declared LLVM
    /// parameter type so the emitted call cannot trip LLVM's bad-signature
    /// assertion (e.g. int widths, or `{i64, ptr}` vs `{ptr, ptr}`).
    pub(super) fn build_this_call_args(
        &mut self,
        callee: FunctionValue<'ctx>,
        params: Option<&[Type]>,
        args: &[Expr],
    ) -> Result<Vec<BasicValueEnum<'ctx>>, String> {
        let llvm_params = callee.get_type().get_param_types();
        let mut arg_vals = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            // Callee's declared LLVM type for this argument (param 0 is `this`).
            let declared_llvm = llvm_params
                .get(i + 1)
                .copied()
                .and_then(basic_metadata_to_basic_type);
            let v = if let Some(ty) = params.and_then(|p| p.get(i)) {
                // A Variant parameter needs the same self-describing shape the
                // user-call path builds (object boxed as `{ 0, object }`,
                // numeric zero marked); plain coercion would reject a pointer.
                let coerced = if ty.name() == "Variant" {
                    self.shape_variant_arg(arg, Some(ty), declared_llvm)?
                } else {
                    self.coerce_user_call_arg(arg, Some(ty), None)?
                };
                Self::meta_to_basic(coerced)?
            } else if declared_llvm.is_some_and(|t| t.is_pointer_type())
                && Self::is_shared_container_ty(&self.infer_expr_type(arg))
            {
                self.container_slot_ptr(arg)?.into()
            } else {
                self.compile_expr(arg)?
            };
            // Final reshape to the exact declared type; a no-op when `v`
            // already has it. This also covers the `params = None` path.
            let shaped = match declared_llvm {
                Some(ty) => coerce_call_arg(self.context, &self.builder, v, ty)?,
                None => v,
            };
            arg_vals.push(shaped);
        }
        Ok(arg_vals)
    }

    /// Convert a coerced call argument back to a plain value for callees
    /// taking `BasicValueEnum` (direct/virtual/interface dispatch).
    pub(super) fn meta_to_basic(
        v: inkwell::values::BasicMetadataValueEnum<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        match v {
            inkwell::values::BasicMetadataValueEnum::ArrayValue(v) => Ok(v.into()),
            inkwell::values::BasicMetadataValueEnum::IntValue(v) => Ok(v.into()),
            inkwell::values::BasicMetadataValueEnum::FloatValue(v) => Ok(v.into()),
            inkwell::values::BasicMetadataValueEnum::PointerValue(v) => Ok(v.into()),
            inkwell::values::BasicMetadataValueEnum::StructValue(v) => Ok(v.into()),
            inkwell::values::BasicMetadataValueEnum::VectorValue(v) => Ok(v.into()),
            inkwell::values::BasicMetadataValueEnum::ScalableVectorValue(_) => {
                Err("codegen: scalable vector cannot be a call argument".to_string())
            }
            inkwell::values::BasicMetadataValueEnum::MetadataValue(_) => {
                Err("codegen: metadata cannot be a call argument".to_string())
            }
        }
    }

    /// Integer types the native container `remove`/`add` overloads accept as
    /// an index, matching the VM's `Value::Int`/`Value::Long` check.
    pub(super) fn is_index_type(ty: &Type) -> bool {
        matches!(
            ty.name(),
            "int" | "long" | "u32" | "u64" | "size" | "byte" | "short" | "u8" | "u16"
        )
    }

    /// Whether the bytecode VM's builtin dispatcher handles
    /// `container.method` natively. Mirrors the method match arms in
    /// `bytecode/vm/call_arraylist.rs`, `call_hashmap.rs` and
    /// `call_iterator.rs`: a method missing there makes the VM fall through to
    /// the `.tr` class vtable, so LLVM codegen must dispatch to the compiled
    /// class method instead of the native bridge.
    pub(super) fn vm_native_handles_container_method(
        container: &str,
        method: &str,
        arg_is_index: bool,
    ) -> bool {
        match container {
            "ArrayList" | "array" => {
                // `remove` is overloaded: the native only accepts an index.
                if method == "remove" {
                    return arg_is_index;
                }
                matches!(
                    method,
                    "add" | "get" | "size" | "set" | "length" | "forEach" | "toString"
                        | "indexOf" | "lastIndexOf" | "filter" | "map" | "contains"
                        | "clear" | "removeAt" | "max" | "min" | "addAll" | "toArray"
                        | "subList" | "slice" | "clone" | "shallowCopy" | "reverse"
                        | "sort" | "isEmpty" | "pop" | "reduce" | "iterator"
                        | "combinations" | "heapify" | "abs"
                )
            }
            "HashMap" => matches!(
                method,
                "put" | "get" | "containsKey" | "keys" | "values" | "entries" | "size"
                    | "remove" | "toString" | "isEmpty" | "clear" | "getOrDefault"
                    | "setDefault" | "putIfAbsent" | "replace" | "containsValue"
                    | "clone" | "update" | "pop" | "popItem" | "computeIfAbsent"
                    | "merge" | "forEach" | "map" | "filter" | "loadFactor" | "rehash"
                    | "reserve" | "equalRange" | "iterator"
            ),
            "Iterator" => matches!(
                method,
                "hasNext" | "next" | "reset" | "forEach" | "forEachRemaining" | "count"
                    | "collect" | "reduce" | "map" | "filter" | "take" | "skip"
                    | "chain" | "any" | "all" | "find" | "position" | "max" | "min"
                    | "nth" | "last" | "sum" | "product"
            ),
            _ => false,
        }
    }

    /// The compiled specialization of a builtin container's `.tr` wrapper
    /// (`ArrayList<string>` -> `ArrayList__string`), or `None` when there is
    /// nothing to instantiate. Wrapper methods live on the specialization; the
    /// bare container name has no class layout or vtable.
    ///
    /// Test-only: calling the wrapper method on a native container handle is
    /// unsafe (its `this` would be the element buffer), so codegen lowers the
    /// wrapper bodies instead. The rule stays here to keep native and VM
    /// dispatch decisions checked in one place.
    #[cfg(test)]
    pub(super) fn container_specialization(&mut self, ty: &Type) -> Option<String> {
        let base = ty.name();
        if !matches!(base, "ArrayList" | "HashMap") || ty.params().is_empty() {
            return None;
        }
        self.find_generic_class_decl(base)?;
        self.instantiate_llvm_class(base, ty.params()).ok()
    }

    /// True when a builtin container call must dispatch to the `.tr` class
    /// method instead of the native: the VM's native dispatcher does not
    /// handle this overload and the specialization exposes the method.
    #[cfg(test)]
    pub(super) fn container_prefers_class_method(
        &mut self,
        ty: &Type,
        method: &str,
        arg_is_index: bool,
    ) -> bool {
        let base = ty.name();
        if !matches!(base, "ArrayList" | "HashMap" | "array") {
            return false;
        }
        if Self::vm_native_handles_container_method(base, method, arg_is_index) {
            return false;
        }
        let Some(mangled) = self.container_specialization(ty) else {
            return false;
        };
        self.class_infos
            .get(&mangled)
            .is_some_and(|info| info.method_names.iter().any(|m| m == method))
    }

    pub(super) fn is_container_mutator(native_name: &str) -> bool {
        matches!(
            native_name,
            "ArrayList_add" | "ArrayList_set" | "ArrayList_remove" | "ArrayList_removeAt"
                | "ArrayList_clear" | "ArrayList_pop" | "ArrayList_addAll"
                | "ArrayList_removeAll" | "ArrayList_retainAll"
                | "HashMap_put" | "HashMap_remove" | "HashMap_clear"
                | "HashMap_putIfAbsent" | "HashMap_replace" | "HashMap_merge"
        )
    }

    /// Identity of a slot that can own a container header, resolved without
    /// compiling `expr` (so it has no side effects): a local's storage or a
    /// field of `this`. Anything else (a call result, an element read) has no
    /// stable slot to write back to.
    pub(super) fn container_slot_key(&self, expr: &Expr) -> Option<ContainerSlotKey<'ctx>> {
        match expr {
            Expr::Identifier(name, _) => self
                .locals
                .get(name.as_str())
                .map(|local| ContainerSlotKey::Slot(local.ptr)),
            Expr::MemberAccess(base, field, _) if matches!(base.as_ref(), Expr::This(_)) => {
                Some(ContainerSlotKey::ThisField(field.clone()))
            }
            // A field of a local object (`h.m`) is a stable slot too: same
            // object alloca, class and field name identify it across GEPs.
            Expr::MemberAccess(base, field, _) => match base.as_ref() {
                Expr::Identifier(name, _) => {
                    let ptr = self.locals.get(name.as_str())?.ptr;
                    let class = self
                        .resolve_class_name(self.infer_expr_type(base).name());
                    Some(ContainerSlotKey::Field {
                        base: ptr,
                        class,
                        field: field.clone(),
                    })
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Address of a container slot identified by `key`, or `None` when the
    /// slot is not a `{ i64, ptr }` container (e.g. a wrapper object field).
    pub(super) fn alias_slot_ptr(
        &mut self,
        key: &ContainerSlotKey<'ctx>,
    ) -> Result<Option<PointerValue<'ctx>>, String> {
        match key {
            ContainerSlotKey::Slot(ptr) => Ok(Some(*ptr)),
            ContainerSlotKey::ThisField(field) => {
                let this = Expr::This(crate::ast::Span::unknown());
                self.container_field_slot(&this, field)
            }
            ContainerSlotKey::Field { base, class, field } => {
                let Some(info) = self.class_infos.get(class).cloned() else {
                    return Ok(None);
                };
                let obj = self
                    .builder
                    .build_load(
                        self.context.ptr_type(AddressSpace::default()),
                        *base,
                        "alias.field.base",
                    )
                    .map_err(|e| format!("alias field base load failed: {:?}", e))?
                    .into_pointer_value();
                emit_field_slot_ptr(
                    self.context,
                    &self.builder,
                    &info,
                    obj,
                    field,
                )
                .map(Some)
            }
        }
    }

    /// Record the slot a container field was copied from. The companion field
    /// created for every shared-container field stores the owner address (or
    /// null when the value has no stable slot), so a later mutation through
    /// the field can write the updated header back.
    pub(super) fn record_field_owner(
        &mut self,
        class_info: &ClassInfo<'ctx>,
        obj_ptr: PointerValue<'ctx>,
        field: &str,
        value_expr: &Expr,
    ) -> Result<(), String> {
        let owner_name = Self::container_owner_field_name(field);
        if !class_info.fields.iter().any(|(n, _)| n == &owner_name) {
            return Ok(());
        }
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let owner: PointerValue<'ctx> =
            if Self::is_shared_container_ty(&self.infer_expr_type(value_expr)) {
                match self.container_slot_key(value_expr) {
                    Some(key) => match self.alias_slot_ptr(&key)? {
                        Some(ptr) => ptr,
                        None => i8_ptr.const_null(),
                    },
                    None => i8_ptr.const_null(),
                }
            } else {
                i8_ptr.const_null()
            };
        emit_field_store(
            self.context,
            &self.builder,
            class_info,
            obj_ptr,
            &owner_name,
            owner.into(),
        )
    }

    /// Mirror an updated container field header into the slot it was copied
    /// from. Without this the owner (e.g. the list an iterator walks) keeps the
    /// stale length after `this.field.add/remove`.
    pub(super) fn write_back_field_owner(
        &mut self,
        class_info: &ClassInfo<'ctx>,
        obj_ptr: PointerValue<'ctx>,
        field: &str,
        value: BasicValueEnum<'ctx>,
    ) -> Result<(), String> {
        let owner_name = Self::container_owner_field_name(field);
        if !class_info.fields.iter().any(|(n, _)| n == &owner_name) {
            return Ok(());
        }
        let owner_slot = emit_field_slot_ptr(
            self.context,
            &self.builder,
            class_info,
            obj_ptr,
            &owner_name,
        )?;
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let owner = self
            .builder
            .build_load(i8_ptr, owner_slot, "field.owner")
            .map_err(|e| format!("field owner load failed: {:?}", e))?
            .into_pointer_value();
        let current = self
            .builder
            .get_insert_block()
            .ok_or_else(|| "codegen: field owner write-back outside a function".to_string())?;
        let store_bb = self
            .context
            .insert_basic_block_after(current, "field.owner.store");
        let merge_bb = self
            .context
            .insert_basic_block_after(store_bb, "field.owner.merge");
        let is_null = self
            .builder
            .build_is_null(owner, "field.owner.null")
            .map_err(|e| format!("field owner null check failed: {:?}", e))?;
        self.builder
            .build_conditional_branch(is_null, merge_bb, store_bb)
            .map_err(|e| format!("field owner branch failed: {:?}", e))?;
        self.builder.position_at_end(store_bb);
        self.builder
            .build_store(owner, value)
            .map_err(|e| format!("field owner store failed: {:?}", e))?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(|e| format!("field owner merge branch failed: {:?}", e))?;
        self.builder.position_at_end(merge_bb);
        Ok(())
    }

    /// Store `val` into `ptr` right after `ptr`'s alloca in the entry block,
    /// so the store dominates every use regardless of the current position.
    fn entry_init_store(
        &self,
        ptr: PointerValue<'ctx>,
        val: BasicValueEnum<'ctx>,
    ) -> Result<(), String> {
        let Some(instr) = ptr.as_instruction() else {
            return Ok(());
        };
        let saved = self.builder.get_insert_block();
        if let Some(block) = instr.get_parent() {
            match instr.get_next_instruction() {
                Some(next) => self.builder.position_at(block, &next),
                None => self.builder.position_at_end(block),
            }
        }
        self.builder
            .build_store(ptr, val)
            .map_err(|e| format!("entry init store failed: {:?}", e))?;
        if let Some(saved) = saved {
            self.builder.position_at_end(saved);
        }
        Ok(())
    }

    /// Remember that `value_expr` (a container held in a slot) was copied into
    /// `map_expr` under `key_val`. A later mutation of the source slot then
    /// writes the updated header back into the map entry.
    pub(super) fn record_container_alias(
        &mut self,
        map_expr: &Expr,
        key_val: BasicValueEnum<'ctx>,
        key_ty: &Type,
        value_expr: &Expr,
    ) -> Result<(), String> {
        if !Self::is_shared_container_ty(&self.infer_expr_type(value_expr)) {
            return Ok(());
        }
        let Some(source) = self.container_slot_key(value_expr) else {
            return Ok(());
        };
        let Some(map) = self.container_slot_key(map_expr) else {
            return Ok(());
        };
        // Only a real container slot can be read back and updated later.
        if self.alias_slot_ptr(&source)?.is_none() {
            return Ok(());
        }
        if self.alias_slot_ptr(&map)?.is_none() {
            return Ok(());
        }
        let key_slot = self
            .build_entry_alloca(key_val.get_type(), "alias.key")
            .map_err(|e| format!("alias key alloca failed: {:?}", e))?;
        // Entry-zero the key so a branchless comparison at a mutation site can
        // read it on paths where this alias was never recorded (the validity
        // flag is false there, so the result is discarded anyway).
        let key_zero: BasicValueEnum<'ctx> = match key_val.get_type() {
            BasicTypeEnum::IntType(t) => t.const_zero().into(),
            BasicTypeEnum::FloatType(t) => t.const_zero().into(),
            BasicTypeEnum::PointerType(t) => t.const_null().into(),
            BasicTypeEnum::StructType(t) => t.const_zero().into(),
            BasicTypeEnum::ArrayType(t) => t.const_zero().into(),
            BasicTypeEnum::VectorType(t) => t.const_zero().into(),
            BasicTypeEnum::ScalableVectorType(t) => t.const_zero().into(),
        };
        self.entry_init_store(key_slot, key_zero)?;
        self.builder
            .build_store(key_slot, key_val)
            .map_err(|e| format!("alias key store failed: {:?}", e))?;
        let valid_slot = self
            .build_entry_alloca(self.context.bool_type().into(), "alias.valid")
            .map_err(|e| format!("alias valid alloca failed: {:?}", e))?;
        // Entry-initialize false so a load on a path that never recorded this
        // alias is defined (and skips the write-back) instead of reading
        // garbage. The record point below sets it true.
        self.entry_init_store(
            valid_slot,
            self.context.bool_type().const_int(0, false).into(),
        )?;
        self.builder
            .build_store(valid_slot, self.context.bool_type().const_int(1, false))
            .map_err(|e| format!("alias valid init failed: {:?}", e))?;
        let map_ty = self.infer_expr_type(map_expr);
        self.container_aliases.push(ContainerAlias {
            source,
            map,
            key_slot,
            key_llvm: key_val.get_type(),
            valid_slot,
            map_ty,
            key_ty: key_ty.clone(),
        });
        Ok(())
    }

    /// Snapshot the container-alias tables at the start of a branch, loop
    /// body or block. Aliases capture an index/key slot that is only
    /// initialized on the path that recorded them, so they must not leak into
    /// a sibling path or the next loop iteration.
    ///
    /// The snapshot is a full copy, not a length: compiling the scope may
    /// *remove* aliases (map mutations, rebinding), and truncating to the old
    /// length afterwards would then keep an alias recorded after the removal
    /// (its index lands inside the old length) and leak it to sibling paths.
    pub(super) fn alias_scope_mark(
        &self,
    ) -> (Vec<ContainerAlias<'ctx>>, Vec<ContainerListAlias<'ctx>>) {
        (
            self.container_aliases.clone(),
            self.container_list_aliases.clone(),
        )
    }

    /// Restore the alias tables to `mark`, dropping every alias recorded (or
    /// removing those dropped) while the scope was compiled.
    pub(super) fn alias_scope_restore(
        &mut self,
        mark: (Vec<ContainerAlias<'ctx>>, Vec<ContainerListAlias<'ctx>>),
    ) {
        self.container_aliases = mark.0;
        self.container_list_aliases = mark.1;
    }

    /// Compile a statement list in its own alias scope: aliases recorded while
    /// compiling it are discarded when it ends.
    pub(super) fn compile_scoped_stmts(&mut self, stmts: &[crate::ast::Stmt]) -> Result<(), String> {
        let mark = self.alias_scope_mark();
        for s in stmts {
            if let Err(e) = self.compile_stmt(s) {
                self.alias_scope_restore(mark);
                return Err(e);
            }
        }
        self.alias_scope_restore(mark);
        Ok(())
    }

    /// A map slot is being mutated at `key` (`None` = every key, e.g. clear).
    /// Aliases into that map at the same key are invalidated: a later
    /// write-back would otherwise clobber the replaced/removed entry. Integer
    /// keys are compared exactly at runtime; other key types keep the
    /// conservative "drop every alias into this map" behavior. Keys of aliases
    /// recorded on a sibling path are never read: their validity flag is false
    /// there (it is entry-initialized false and set true only where recorded).
    pub(super) fn invalidate_map_aliases(
        &mut self,
        map_expr: &Expr,
        key: Option<(BasicValueEnum<'ctx>, &Type)>,
        value: Option<&Expr>,
    ) {
        let Some(map) = self.container_slot_key(map_expr) else {
            return;
        };
        let value_source = value.and_then(|v| self.container_slot_key(v));
        let int_key = match &key {
            Some((k, t)) if k.is_int_value() && Self::is_index_type(t) => *k,
            _ => {
                self.container_aliases.retain(|alias| alias.map != map);
                return;
            }
        };
        let aliases: Vec<ContainerAlias<'ctx>> = self
            .container_aliases
            .iter()
            .filter(|alias| alias.map == map)
            .cloned()
            .collect();
        for alias in aliases {
            if !alias.key_llvm.is_int_type() {
                continue;
            }
            // Storing the alias' own source at its key keeps it valid.
            if value_source.as_ref() == Some(&alias.source) {
                continue;
            }
            let cur_valid = match self.builder.build_load(
                self.context.bool_type(),
                alias.valid_slot,
                "inval.valid",
            ) {
                Ok(v) => v.into_int_value(),
                Err(_) => continue,
            };
            let old_key = match self.builder.build_load(
                alias.key_llvm,
                alias.key_slot,
                "inval.key",
            ) {
                Ok(v) => v.into_int_value(),
                Err(_) => continue,
            };
            let new_key = int_key.into_int_value();
            let i64_ty = self.context.i64_type();
            let old_w = match self.builder.build_int_cast(old_key, i64_ty, "inval.key.old") {
                Ok(v) => v,
                Err(_) => continue,
            };
            let new_w = match self.builder.build_int_cast(new_key, i64_ty, "inval.key.new") {
                Ok(v) => v,
                Err(_) => continue,
            };
            let same_key = match self.builder.build_int_compare(
                inkwell::IntPredicate::EQ,
                old_w,
                new_w,
                "inval.key.eq",
            ) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let not_same = match self.builder.build_not(same_key, "inval.key.not") {
                Ok(v) => v,
                Err(_) => continue,
            };
            let next_valid = match self
                .builder
                .build_and(cur_valid, not_same, "inval.key.next")
            {
                Ok(v) => v,
                Err(_) => continue,
            };
            let _ = self.builder.build_store(alias.valid_slot, next_valid);
        }
    }

    /// A container slot was rebound (assigned a different container in
    /// place): every alias that references it, as source or as owner, is
    /// stale. Keeping one would write the new header into the old entry and
    /// corrupt it (e.g. `groupby` reusing `currentGroup` for the next group).
    pub(super) fn note_container_rebind(&mut self, key: &ContainerSlotKey<'ctx>) {
        self.container_aliases
            .retain(|alias| &alias.source != key && &alias.map != key);
        self.container_list_aliases
            .retain(|alias| &alias.source != key && &alias.list != key);
    }

    /// A list slot is being mutated through the normal path (any operation
    /// that can shift or replace elements): indexed aliases into it are stale.
    pub(super) fn note_container_list_mutation(&mut self, list_expr: &Expr) {
        if let Some(key) = self.container_slot_key(list_expr) {
            self.container_list_aliases
                .retain(|alias| alias.list != key);
        }
    }

    /// Remember that container `value_expr` was stored at a list element.
    pub(super) fn record_container_list_alias(
        &mut self,
        list_expr: &Expr,
        index_slot: PointerValue<'ctx>,
        index_llvm: BasicTypeEnum<'ctx>,
        value_expr: &Expr,
    ) -> Result<(), String> {
        if !Self::is_shared_container_ty(&self.infer_expr_type(value_expr)) {
            return Ok(());
        }
        let Some(source) = self.container_slot_key(value_expr) else {
            return Ok(());
        };
        let Some(list) = self.container_slot_key(list_expr) else {
            return Ok(());
        };
        if self.alias_slot_ptr(&list)?.is_none() {
            return Ok(());
        }
        self.container_list_aliases.push(ContainerListAlias {
            source,
            list,
            index_slot,
            index_llvm,
        });
        Ok(())
    }

    /// `let x = container.get(i)`: the element is snapshotted by value, so
    /// remember the owning element slot. A later mutation of `x` writes the
    /// updated header back (the VM shares the reference instead).
    pub(super) fn record_get_element_alias(
        &mut self,
        name: &str,
        init: &Expr,
    ) -> Result<(), String> {
        let Expr::Call(callee, call_args, _, _) = init else {
            return Ok(());
        };
        let Expr::MemberAccess(obj, method, _) = &**callee else {
            return Ok(());
        };
        if method != "get" || call_args.len() != 1 || !Self::is_pure_index(&call_args[0]) {
            return Ok(());
        }
        let Some(elem_ty) = self.container_index_element_type(obj) else {
            return Ok(());
        };
        if !Self::is_shared_container_ty(&elem_ty) || self.container_slot_key(obj).is_none() {
            return Ok(());
        }
        let index_ty = self.infer_expr_type(&call_args[0]);
        let index_val = self.compile_expr(&call_args[0])?;
        let index_slot = self
            .build_entry_alloca(index_val.get_type(), "alias.get.idx")
            .map_err(|e| format!("alias get index alloca failed: {:?}", e))?;
        self.builder
            .build_store(index_slot, index_val)
            .map_err(|e| format!("alias get index store failed: {:?}", e))?;
        let value_ident = Expr::Identifier(name.to_string(), crate::ast::Span::unknown());
        if self.infer_expr_type(obj).name() == "HashMap" {
            self.record_container_alias(obj, index_val, &index_ty, &value_ident)?;
        } else {
            self.record_container_list_alias(
                obj,
                index_slot,
                index_val.get_type(),
                &value_ident,
            )?;
        }
        Ok(())
    }

    /// Runtime check that this alias was not invalidated at its key. Cleared by
    /// a `put`/`remove` at the same key (see `invalidate_map_aliases`).
    fn alias_is_valid(
        &mut self,
        alias: &ContainerAlias<'ctx>,
    ) -> Result<inkwell::values::IntValue<'ctx>, String> {
        self.builder
            .build_load(self.context.bool_type(), alias.valid_slot, "guard.valid")
            .map_err(|e| format!("guard valid load failed: {:?}", e))
            .map(|v| v.into_int_value())
    }

    /// Write a mutated container header back into every map entry aliasing
    /// `source`, then cascade: the map slot may itself be stored in another
    /// map. `depth` bounds cycles (`m.put(k, m)` style aliases). Each write is
    /// guarded so an entry since replaced or removed at that key is skipped.
    pub(super) fn propagate_container_aliases(
        &mut self,
        source: &ContainerSlotKey<'ctx>,
        value: BasicValueEnum<'ctx>,
        depth: u32,
    ) -> Result<(), String> {
        const MAX_ALIAS_DEPTH: u32 = 8;
        if depth >= MAX_ALIAS_DEPTH {
            return Ok(());
        }
        let aliases: Vec<ContainerAlias<'ctx>> = self
            .container_aliases
            .iter()
            .filter(|alias| &alias.source == source)
            .cloned()
            .collect();
        for alias in aliases {
            let Some(map_ptr) = self.alias_slot_ptr(&alias.map)? else {
                continue;
            };
            let value_ty = alias
                .map_ty
                .params()
                .get(1)
                .cloned()
                .unwrap_or_else(|| Type::simple("Variant"));
            let Some(cur_fn) = self
                .builder
                .get_insert_block()
                .and_then(|b| b.get_parent())
            else {
                continue;
            };
            // Only touch the map/key on a path where the record ran: its
            // alloca may be uninitialized elsewhere.
            let valid = self.alias_is_valid(&alias)?;
            let check_bb = self.context.append_basic_block(cur_fn, "alias.check");
            let write_bb = self.context.append_basic_block(cur_fn, "alias.writeback");
            let merge_bb = self.context.append_basic_block(cur_fn, "alias.merge");
            self.builder
                .build_conditional_branch(valid, check_bb, merge_bb)
                .map_err(|e| format!("alias guard branch failed: {:?}", e))?;
            self.builder.position_at_end(check_bb);
            let map = self
                .builder
                .build_load(self.container_type(), map_ptr, "alias.map.val")
                .map_err(|e| format!("alias map load failed: {:?}", e))?;
            let key = self
                .builder
                .build_load(alias.key_llvm, alias.key_slot, "alias.key.val")
                .map_err(|e| format!("alias key load failed: {:?}", e))?;
            // `get` cannot tell a missing key from a stored empty/null
            // container (both carry TV_NULL), so ask containsKey for presence.
            let present = self
                .compile_native_call_declared(
                    "HashMap_containsKey",
                    &[map, key],
                    &[alias.map_ty.clone(), alias.key_ty.clone()],
                    None,
                )?
                .into_int_value();
            self.builder
                .build_conditional_branch(present, write_bb, merge_bb)
                .map_err(|e| format!("alias present branch failed: {:?}", e))?;
            self.builder.position_at_end(write_bb);
            let updated = self.compile_native_call_declared(
                "HashMap_put",
                &[map, key, value],
                &[alias.map_ty.clone(), alias.key_ty.clone(), value_ty],
                Some(&alias.map_ty),
            )?;
            self.builder
                .build_store(map_ptr, updated)
                .map_err(|e| format!("alias map store failed: {:?}", e))?;
            self.propagate_container_aliases(&alias.map, updated, depth + 1)?;
            if self
                .builder
                .get_insert_block()
                .and_then(|b| b.get_terminator())
                .is_none()
            {
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(|e| format!("alias writeback branch failed: {:?}", e))?;
            }
            self.builder.position_at_end(merge_bb);
        }
        let list_aliases: Vec<ContainerListAlias<'ctx>> = self
            .container_list_aliases
            .iter()
            .filter(|alias| &alias.source == source)
            .cloned()
            .collect();
        for alias in list_aliases {
            let Some(list_ptr) = self.alias_slot_ptr(&alias.list)? else {
                continue;
            };
            let list = self
                .builder
                .build_load(self.container_type(), list_ptr, "listalias.list")
                .map_err(|e| format!("list alias load failed: {:?}", e))?;
            let BasicValueEnum::StructValue(list) = list else {
                continue;
            };
            let raw_index = self
                .builder
                .build_load(alias.index_llvm, alias.index_slot, "listalias.idx")
                .map_err(|e| format!("list alias index load failed: {:?}", e))?;
            let index = self
                .cast_value_to_type(raw_index, self.context.i64_type().into())?
                .into_int_value();
            let tag = self
                .context
                .i32_type()
                .const_int(native_bridge::TV_ARRAY as u64, false);
            self.store_slot_element(list, index, value, tag)?;
        }
        Ok(())
    }

    /// Store the updated container back into a receiver location so mutations
    /// persist across the value-copy native bridge. Supports local variables
    /// and `this.field` / `obj.field` receivers.
    pub(super) fn store_back_container(
        &mut self,
        receiver: &Expr,
        result: BasicValueEnum<'ctx>,
    ) -> Result<(), String> {
        match receiver {
            Expr::Identifier(name, _) => {
                let local_ptr = if let Some(local) = self.locals.get(name.as_str()) {
                    let local_ptr = local.ptr;
                    self.builder
                        .build_store(local_ptr, result)
                        .map_err(|e| {
                            format!("codegen: store back container local '{}' failed: {:?}", name, e)
                        })?;
                    Some(local_ptr)
                } else {
                    None
                };
                if let Some(local_ptr) = local_ptr {
                    // A map may hold a copy of this container; refresh it.
                    self.propagate_container_aliases(
                        &ContainerSlotKey::Slot(local_ptr),
                        result,
                        0,
                    )?;
                    return Ok(());
                }
                // Module-level containers (e.g. DataFile's `_cache`) are
                // identifiers too; mutators such as `put` return a new handle
                // that must be written back to the global slot.
                if let Some(g) = self
                    .global_key(name.as_str())
                    .and_then(|key| self.globals.get(&key))
                {
                    let global_ptr = g.ptr;
                    self.builder
                        .build_store(global_ptr, result)
                        .map_err(|e| {
                            format!("codegen: store back container global '{}' failed: {:?}", name, e)
                        })?;
                }
                Ok(())
            }
            Expr::MemberAccess(obj, field, _) => {
                let (base_ptr, class_name) = if let Expr::This(_) = &**obj {
                    match (self.current_this, &self.current_class_name) {
                        (Some(this_ptr), Some(class_name)) => (this_ptr, class_name.clone()),
                        _ => return Ok(()),
                    }
                } else {
                    let base_val = self.compile_expr(obj)?;
                    if !base_val.is_pointer_value() {
                        return Ok(());
                    }
                    let base_ty = self.infer_expr_type(obj);
                    (base_val.into_pointer_value(), self.resolve_class_name(base_ty.name()))
                };
                if let Some(class_info) = self.class_infos.get(&class_name).cloned() {
                    emit_field_store(
                        self.context,
                        &self.builder,
                        &class_info,
                        base_ptr,
                        field,
                        result,
                    )
                    .map_err(|e| {
                        format!("codegen: store back container field '{}.{}' failed: {:?}", class_name, field, e)
                    })?;
                    // The field may be a copy of a caller's container: mirror
                    // the updated header into the owning slot.
                    self.write_back_field_owner(&class_info, base_ptr, field, result)?;
                    if matches!(&**obj, Expr::This(_)) {
                        self.propagate_container_aliases(
                            &ContainerSlotKey::ThisField(field.clone()),
                            result,
                            0,
                        )?;
                    }
                }
                Ok(())
            }
            // A mutator applied to `container.get(i)`: the native bridge
            // returns a new container by value, so write it back into the
            // source array's TitrateValue payload slot.
            Expr::Call(callee, call_args, _, _) => {
                if let Expr::MemberAccess(_, method, _) = &**callee {
                    if method == "get" && call_args.len() == 1 {
                        return self.store_back_array_element(receiver, &call_args[0], result);
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Write `result` into the payload slot of `container.get(index)`.
    fn store_back_array_element(
        &mut self,
        receiver: &Expr,
        index: &Expr,
        result: BasicValueEnum<'ctx>,
    ) -> Result<(), String> {
        let Expr::Call(callee, _, _, _) = receiver else {
            return Ok(());
        };
        let Expr::MemberAccess(obj, _, _) = &**callee else {
            return Ok(());
        };
        // A HashMap value is returned by copy; write the updated value back
        // with `HashMap_put(map, key, value)`.
        if self.infer_expr_type(obj).name() == "HashMap" {
            let map_val = self.compile_expr(obj)?;
            let key_val = self.compile_expr(index)?;
            let map_ty = self.infer_expr_type(obj);
            let key_ty = self.infer_expr_type(index);
            let value_ty = map_ty
                .params()
                .get(1)
                .cloned()
                .unwrap_or_else(|| Type::simple("array"));
            let updated = self.compile_native_call(
                "HashMap_put",
                &[map_val, key_val, result],
                &[map_ty, key_ty, value_ty],
            )?;
            // HashMap_put returns a new map (value-copy bridge); store it back
            // into the receiver slot so subsequent gets see the mutation.
            return self.store_back_container(obj, updated);
        }
        let arr_val = self.compile_expr(obj)?;
        let sv = match arr_val {
            BasicValueEnum::StructValue(sv) => sv,
            _ => return Ok(()),
        };
        let data_ptr = match self.builder.build_extract_value(sv, 1, "writeback.data") {
            Ok(v) => v.into_pointer_value(),
            Err(_) => return Ok(()),
        };
        let idx_raw = self.compile_expr(index)?;
        if !idx_raw.is_int_value() {
            return Ok(());
        }
        let idx_val = idx_raw.into_int_value();
        let i64_ty = self.context.i64_type();
        let idx_i64 = if idx_val.get_type().get_bit_width() < 64 {
            match self.builder.build_int_z_extend(idx_val, i64_ty, "writeback.idx") {
                Ok(v) => v,
                Err(_) => return Ok(()),
            }
        } else {
            idx_val
        };
        let byte_ty = self.context.i8_type();
        let offset = match self.builder.build_int_mul(
            idx_i64,
            i64_ty.const_int(24, false),
            "writeback.offset",
        ) {
            Ok(v) => v,
            Err(_) => return Ok(()),
        };
        let elem = unsafe {
            self.builder
                .build_gep(byte_ty, data_ptr, &[offset], "writeback.elem")
        }
        .map_err(|e| format!("writeback elem failed: {:?}", e))?;
        let payload = unsafe {
            self.builder.build_gep(
                byte_ty,
                elem,
                &[i64_ty.const_int(8, false)],
                "writeback.payload",
            )
        }
        .map_err(|e| format!("writeback payload failed: {:?}", e))?;
        let ptr = self.context.ptr_type(inkwell::AddressSpace::default());
        let payload_typed = self
            .builder
            .build_bit_cast(payload, ptr, "writeback.cast")
            .map_err(|e| format!("writeback cast failed: {:?}", e))?
            .into_pointer_value();
        self.builder
            .build_store(payload_typed, result)
            .map_err(|e| format!("writeback store failed: {:?}", e))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overload_symbol_distinguishes_same_arity_signatures() {
        let context = inkwell::context::Context::create();
        let module = context.create_module("overload_symbols");
        let ptr_ty = context.ptr_type(AddressSpace::default());
        let first_ty = context
            .void_type()
            .fn_type(&[ptr_ty.into(), context.f64_type().into()], false);
        // First overload keeps the bare name.
        assert_eq!(
            LlvmBackend::overload_symbol(&module, "M_times", 2, first_ty),
            "M_times"
        );
        module.add_function("M_times", first_ty, None);
        // Same arity, different parameter type: must not reuse the first symbol.
        let second_ty = context
            .void_type()
            .fn_type(&[ptr_ty.into(), ptr_ty.into()], false);
        let name = LlvmBackend::overload_symbol(&module, "M_times", 2, second_ty);
        assert_ne!(name, "M_times");
        assert!(name.starts_with("M_times__t"), "{}", name);
    }

    #[test]
    fn coerce_call_arg_reshapes_container_to_fat_pointer() {
        let context = inkwell::context::Context::create();
        let module = context.create_module("coerce_reshape");
        let builder = context.create_builder();
        let fn_ty = context.void_type().fn_type(&[], false);
        let f = module.add_function("coerce_harness", fn_ty, None);
        let entry = context.append_basic_block(f, "entry");
        builder.position_at_end(entry);

        let ptr_ty = context.ptr_type(AddressSpace::default());
        let container = context.struct_type(&[context.i64_type().into(), ptr_ty.into()], false);
        let fat = build_interface_fat_ptr_type(&context);
        let slot = builder.build_alloca(container, "arg").expect("alloca");
        let value = container.const_named_struct(&[
            context.i64_type().const_int(3, false).into(),
            ptr_ty.const_null().into(),
        ]);
        builder.build_store(slot, value).expect("store");
        let loaded = builder.build_load(container, slot, "arg.val").expect("load");

        let shaped = coerce_call_arg(&context, &builder, loaded, fat.into()).expect("coerce");
        assert!(shaped.is_struct_value());
        assert_eq!(shaped.into_struct_value().get_type(), fat);
    }

    #[test]
    fn variant_scalar_arg_is_boxed() {
        let context = inkwell::context::Context::create();
        let backend = LlvmBackend::new(&context, "variant_arg_box");
        let fn_ty = context.void_type().fn_type(&[], false);
        let f = backend.module.add_function("variant_box_host", fn_ty, None);
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);

        let variant_ty = llvm_types::llvm_type(&context, &Type::simple("Variant")).expect("Variant type");
        assert!(variant_ty.is_struct_type());

        let int_arg = context.i32_type().const_int(42, false);
        let boxed = backend
            .coerce_native_arg_value(int_arg.into(), &Type::simple("Variant"))
            .expect("int Variant arg should box");
        assert_eq!(boxed.get_type(), variant_ty);

        let double_arg = context.f64_type().const_float(2.5);
        let boxed_double = backend
            .coerce_native_arg_value(double_arg.into(), &Type::simple("Variant"))
            .expect("double Variant arg should box");
        assert_eq!(boxed_double.get_type(), variant_ty);

        // A non-Variant scalar must pass through untouched.
        let plain = backend
            .coerce_native_arg_value(int_arg.into(), &Type::simple("int"))
            .expect("int arg should pass through");
        assert!(plain.is_int_value());

        backend.builder.build_return(None).expect("return");
        assert!(backend.module.verify().is_ok(), "invalid IR after Variant boxing");
    }

    #[test]
    fn wrap_interface_this_ptr_uses_one_placeholder_vtable() {
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "iface_this_wrap");
        let ptr_ty = context.ptr_type(AddressSpace::default());
        let f = backend.module.add_function(
            "this_host",
            context.void_type().fn_type(&[ptr_ty.into()], false),
            None,
        );
        let entry = context.append_basic_block(f, "entry");
        backend.builder.position_at_end(entry);
        backend.current_this = Some(f.get_nth_param(0).unwrap().into_pointer_value());
        backend.current_class_name = Some("Iterator".to_string());

        let names = vec!["hasNext".to_string(), "next".to_string()];
        let fat = backend
            .wrap_interface_this_ptr("Iterator", &names)
            .expect("wrap this");
        assert!(fat.is_struct_value());
        assert_eq!(fat.into_struct_value().get_type().count_fields(), 2);

        backend
            .wrap_interface_this_ptr("Iterator", &names)
            .expect("wrap this again");
        let placeholders = backend
            .module
            .get_globals()
            .filter(|g| {
                g.get_name()
                    .to_str()
                    .unwrap_or("")
                    .starts_with("_iface_default_vt_Iterator")
            })
            .count();
        assert_eq!(placeholders, 1);
    }

    /// A closure bound to an erased type parameter keeps its fat pair: the
    /// parameter slot must not be a bare pointer that truncates the capture.
    #[test]
    fn fn_param_widens_erased_pointer_slot() {
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "fn_param_slot");
        let ptr_ty = context.ptr_type(AddressSpace::default());
        let pair_ty = context.struct_type(&[ptr_ty.into(), ptr_ty.into()], false);
        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[pair_ty.into()], false),
            None,
        );
        backend
            .builder
            .position_at_end(context.append_basic_block(host, "entry"));
        let val = host.get_nth_param(0).expect("pair param");
        backend
            .bind_param("g", &Type::simple("U"), val)
            .expect("bind fn to erased param");
        let local = backend.locals.get("g").expect("g binding");
        assert_eq!(local.ty, pair_ty.into(), "slot must hold the fat pair");
        backend.builder.build_return(None).expect("return");
        assert!(backend.module.verify().is_ok());
    }

    /// The resolved callee signature wins over an erased parameter name: a fn
    /// argument must not be cast down to a trampoline pointer.
    #[test]
    fn fn_call_arg_prefers_resolved_pair_over_erased_param() {
        use crate::ast::Span;

        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "fn_arg_shape");
        let ptr_ty = context.ptr_type(AddressSpace::default());
        let pair_ty = context.struct_type(&[ptr_ty.into(), ptr_ty.into()], false);
        let host = backend.module.add_function(
            "host",
            context.void_type().fn_type(&[], false),
            None,
        );
        backend
            .builder
            .position_at_end(context.append_basic_block(host, "entry"));
        let slot = backend.builder.build_alloca(pair_ty, "g").expect("alloca");
        backend
            .builder
            .build_store(
                slot,
                pair_ty.const_named_struct(&[
                    ptr_ty.const_null().into(),
                    ptr_ty.const_null().into(),
                ]),
            )
            .expect("store");
        backend.locals.insert(
            "g".to_string(),
            LocalVar {
                ptr: slot,
                ty: pair_ty.into(),
                titrate_type: Some("fn".to_string()),
                full_type: None,
                shared: false,
                closure_sig: None,
            },
        );

        let coerced = backend
            .coerce_user_call_arg(
                &Expr::Identifier("g".to_string(), Span::unknown()),
                Some(&Type::simple("U")),
                Some(pair_ty.into()),
            )
            .expect("coerce fn arg");
        let coerced = match coerced {
            inkwell::values::BasicMetadataValueEnum::StructValue(sv) => sv,
            other => panic!("expected the fat pair, got {:?}", other),
        };
        assert_eq!(coerced.get_type(), pair_ty);
        backend.builder.build_return(None).expect("return");
        assert!(backend.module.verify().is_ok());
    }
}

