// Class and interface declaration lowering

use super::types as llvm_types;
use super::vtable::{build_class_struct_type, build_interface_fat_ptr_type, collect_transitive_interfaces, create_interface_vtable, create_vtable_global, pre_register_interface_vtable, ClassInfo, InterfaceInfo};
use super::{IfaceMethodSig, LlvmBackend};
use crate::ast::{ClassDecl, ClassMember, InterfaceDecl, Stmt, Type};
use inkwell::AddressSpace;
use inkwell::types::{BasicType, BasicTypeEnum};
use inkwell::values::{BasicValueEnum, FunctionValue};
use std::collections::HashMap;

impl<'ctx> LlvmBackend<'ctx> {
    /// LLVM type of a class field. Interface-typed fields must hold the same
    /// fat pointer `{ object, vtable }` that locals and returns use; lowering
    /// them to an opaque pointer would truncate the value and lose its vtable.
    pub(super) fn class_field_llvm_type(&self, typ: &Type) -> Result<BasicTypeEnum<'ctx>, String> {
        if self.is_interface_ty(typ) {
            return Ok(build_interface_fat_ptr_type(self.context).into());
        }
        llvm_types::llvm_type(self.context, typ)
    }

    /// Hidden companion field stored next to a shared-container field. It
    /// holds the address of the slot the container was copied from, so a
    /// mutation through the field can write the updated `{ len, data }`
    /// header back to the owner. The VM shares the reference; a field only
    /// holds a by-value copy.
    pub(super) fn container_owner_field_name(field: &str) -> String {
        format!("$owner${}", field)
    }

    /// Append a class field and, for a shared-container field, its hidden
    /// owner companion. The owner is a plain pointer, zero-initialized by the
    /// allocation memset, and set whenever a container from another slot is
    /// stored into the field.
    fn push_class_field(
        &self,
        field: &crate::ast::FieldDecl,
        field_types: &mut HashMap<String, BasicTypeEnum<'ctx>>,
        field_decls: &mut Vec<crate::ast::FieldDecl>,
    ) -> Result<(), String> {
        field_types.insert(field.name.clone(), self.class_field_llvm_type(&field.typ)?);
        field_decls.push(field.clone());
        if Self::is_shared_container_ty(&field.typ) {
            let owner = Self::container_owner_field_name(&field.name);
            field_types.insert(
                owner.clone(),
                self.context.ptr_type(AddressSpace::default()).into(),
            );
            field_decls.push(crate::ast::FieldDecl {
                access: field.access.clone(),
                name: owner,
                typ: field.typ.clone(),
                init: None,
                span: field.span,
            });
        }
        Ok(())
    }

    /// Build the LLVM struct type for a class declaration, recursively
    /// embedding parent fields. Used when the parent class is declared after
    /// the child and its ClassInfo is not yet available.
    pub(super) fn build_class_struct_type_for(&self, class_decl: &ClassDecl) -> Result<inkwell::types::StructType<'ctx>, String> {
        let mut field_types: HashMap<String, BasicTypeEnum<'ctx>> = HashMap::new();
        let mut field_decls: Vec<crate::ast::FieldDecl> = Vec::new();
        for member in &class_decl.members {
            if let ClassMember::Field(field) = member {
                self.push_class_field(field, &mut field_types, &mut field_decls)?;
            }
        }
        let parent_struct_type = if let Some(parent) = &class_decl.parent {
            let parent_name = parent.name();
            if let Some(pi) = self.class_infos.get(parent_name) {
                Some(pi.struct_type)
            } else if let Some(pd) = self.class_decls.get(parent_name).cloned() {
                Some(self.build_class_struct_type_for(&pd)?)
            } else {
                None
            }
        } else {
            None
        };
        Ok(build_class_struct_type(
            self.context,
            &class_decl.name,
            &field_decls,
            &field_types,
            parent_struct_type,
        ))
    }

    /// Full vtable method-name order for a class: root-most ancestor methods
    /// first, then this class's own. Both the skeleton `ClassInfo` and the
    /// final vtable use it, so a virtual call made while the class is still
    /// compiling indexes the same slots as the finished vtable.
    fn class_vtable_names(&self, class_decl: &ClassDecl) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        let mut chain: Vec<String> = Vec::new();
        let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut cur = class_decl.parent.as_ref().map(|t| t.name().to_string());
        while let Some(pname) = cur {
            if visited.contains(&pname) {
                break;
            }
            visited.insert(pname.clone());
            chain.push(pname.clone());
            cur = self
                .class_decls
                .get(&pname)
                .and_then(|cd| cd.parent.as_ref().map(|t| t.name().to_string()));
        }
        for pname in chain.iter().rev() {
            let parent_order: Vec<String> = if let Some(pi) = self.class_infos.get(pname) {
                pi.method_names.clone()
            } else if let Some(pd) = self.class_decls.get(pname) {
                pd.members
                    .iter()
                    .filter_map(|m| match m {
                        ClassMember::Method(mm) => Some(mm.name.clone()),
                        _ => None,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            for mname in parent_order {
                if !all.contains(&mname) {
                    all.push(mname);
                }
            }
            if let Some(pd) = self.class_decls.get(pname) {
                for m in &pd.members {
                    if let ClassMember::Method(mm) = m {
                        if !all.contains(&mm.name) {
                            all.push(mm.name.clone());
                        }
                    }
                }
            }
        }
        for m in &class_decl.members {
            match m {
                ClassMember::Method(mm) | ClassMember::Constructor(mm)
                    if !all.contains(&mm.name) =>
                {
                    all.push(mm.name.clone());
                }
                _ => {}
            }
        }
        all
    }

    /// Register a class skeleton (struct type and fields) before any method
    /// body is compiled, so `new OtherClass(...)` inside an earlier class's
    /// methods resolves even when that class is declared later.
    pub(super) fn register_class_skeleton(&mut self, class_decl: &ClassDecl) -> Result<(), String> {
        let class_name = class_decl.name.clone();
        if self.class_infos.contains_key(&class_name) {
            return Ok(());
        }
        let mut field_types: HashMap<String, BasicTypeEnum<'ctx>> = HashMap::new();
        let mut field_decls: Vec<crate::ast::FieldDecl> = Vec::new();
        for member in &class_decl.members {
            match member {
                ClassMember::Field(field) => {
                    self.push_class_field(field, &mut field_types, &mut field_decls)?;
                    self.field_titrate_type_names.insert(
                        format!("{}_{}", class_name, field.name),
                        field.typ.clone(),
                    );
                }
                ClassMember::Method(_) | ClassMember::Constructor(_) => {}
            }
        }
        let struct_type = self.build_class_struct_type_for(class_decl)?;
        let fields = field_decls
            .iter()
            .map(|f| {
                let ft = field_types.get(&f.name).copied()
                    .unwrap_or_else(|| self.context.ptr_type(AddressSpace::default()).into());
                (f.name.clone(), ft)
            })
            .collect();
        self.class_infos.insert(class_name.clone(), ClassInfo {
            name: class_name,
            struct_type,
            fields,
            // Full prefix-stable order, not just this class's own methods: a
            // virtual call made before the class finishes compiling must index
            // the same slots as the final vtable.
            method_names: self.class_vtable_names(class_decl),
            constructor: None,
            vtable_global: None,
            parent: class_decl.parent.as_ref().map(|t| t.name().to_string()),
            ifaces: class_decl.ifaces.iter().map(|t| t.name().to_string()).collect(),
        });
        Ok(())
    }

    /// Compile a class declaration: build struct type, compile methods, create vtable.
    pub(super) fn compile_class_decl(&mut self, class_decl: &ClassDecl) -> Result<(), String> {
        // A concrete class extending a generic instantiation (e.g.
        // `class Child extends Base<int>`) links to the specialization:
        // instantiate the parent first and rewrite the link to the
        // mangled name so struct layout, super calls, and vtable
        // chains all resolve through one compiled parent.
        let normalized;
        let class_decl = match &class_decl.parent {
            Some(p) if !p.params().is_empty() => {
                let mangled = self.instantiate_llvm_class(p.name(), p.params())?;
                let mut owned = class_decl.clone();
                owned.parent = Some(Type::generic(&mangled, vec![]));
                normalized = owned;
                &normalized
            }
            _ => class_decl,
        };
        if class_decl.parent.as_ref().is_some_and(|p| p.params().is_empty())
            && self
                .class_decls
                .get(&class_decl.name)
                .is_some_and(|d| d.parent != class_decl.parent)
        {
            self.class_decls
                .insert(class_decl.name.clone(), class_decl.clone());
        }
        let class_name = class_decl.name.clone();
        // A class can be requested from `new B()` inside another class's
        // method, which is itself running inside this function's caller.
        // Skip re-entrant / already-finished declarations; `classes_compiling`
        // also breaks constructor cycles between two classes.
        if self.classes_compiled.contains(&class_name)
            || !self.classes_compiling.insert(class_name.clone())
        {
            return Ok(());
        }
        let _type_id = self.next_type_id;
        self.next_type_id += 1;

        // Interfaces inherited through `extends` need their own vtables for
        // this class, and their default bodies must be visible to the derived
        // interface's slot fill. Register provisional tables before any method
        // body compiles: an `as` cast inside a method would otherwise recurse
        // into this same build while the class is still incomplete.
        self.prepare_interface_vtables_for_class(class_decl);

        // Collect field types.
        let mut field_types: HashMap<String, BasicTypeEnum<'ctx>> = HashMap::new();
        let mut field_decls: Vec<crate::ast::FieldDecl> = Vec::new();
        let mut method_names: Vec<String> = Vec::new();
        let mut constructor: Option<FunctionValue> = None;

        for member in &class_decl.members {
            match member {
                ClassMember::Field(field) => {
                    self.push_class_field(field, &mut field_types, &mut field_decls)?;
                    // Cache the Titrate type name for this field so that
                    // infer_expr_type can resolve field types (e.g., this._adj -> HashMap).
                    self.field_titrate_type_names.insert(
                        format!("{}_{}", class_name, field.name),
                        field.typ.clone(),
                    );
                }
                ClassMember::Method(method) => {
                    method_names.push(method.name.clone());
                }
                ClassMember::Constructor(method) => {
                    method_names.push(method.name.clone());
                    // We'll compile the constructor and set it later.
                }
            }
        }

        // Pre-register this class's own vtable before any method body runs.
        // An `is <Class>` inside a method (e.g. `other is Optional` in
        // `Optional.equals`) needs the class's vtable to exist; the final
        // vtable is only built after the methods compile. `set_vtable_global`
        // reuses a global of the same shape, so this null-filled placeholder is
        // filled in place later and cannot leave a dangling suffixed symbol.
        {
            let own_vtable_names = self.class_vtable_names(class_decl);
            let vtable_name = format!("_vtable_{}", class_name);
            if !own_vtable_names.is_empty() && self.module.get_global(&vtable_name).is_none() {
                let i8_ptr = self.context.ptr_type(AddressSpace::default());
                let arr_ty = i8_ptr.array_type(own_vtable_names.len() as u32);
                let global = self.module.add_global(arr_ty, None, &vtable_name);
                global.set_initializer(
                    &i8_ptr.const_array(&vec![i8_ptr.const_null(); own_vtable_names.len()]),
                );
            }
        }

        // Build the struct type, embedding the parent's fields (after the
        // vtable pointer) so the parent's constructor and inherited field
        // access operate on the same offsets.
        let parent_struct_type = if let Some(parent) = &class_decl.parent {
            let parent_name = parent.name();
            if let Some(pi) = self.class_infos.get(parent_name) {
                Some(pi.struct_type)
            } else if let Some(pd) = self.class_decls.get(parent_name).cloned() {
                Some(self.build_class_struct_type_for(&pd)?)
            } else {
                None
            }
        } else {
            None
        };
        let struct_type = build_class_struct_type(
            self.context,
            &class_name,
            &field_decls,
            &field_types,
            parent_struct_type,
        );

        // Collect the FULL field list (inherited fields first, then own
        // fields) so `field_index` resolves inherited fields and the GEP
        // offsets match the struct layout.
        let mut fields: Vec<(String, BasicTypeEnum<'ctx>)> = Vec::new();
        {
            let mut chain: Vec<String> = Vec::new();
            let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut cur = class_decl
                .parent
                .as_ref()
                .map(|t| t.name().to_string());
            while let Some(pname) = cur {
                if visited.contains(&pname) {
                    break;
                }
                visited.insert(pname.clone());
                chain.push(pname.clone());
                cur = self
                    .class_decls
                    .get(&pname)
                    .and_then(|cd| cd.parent.as_ref().map(|t| t.name().to_string()));
            }
            for pname in chain.iter().rev() {
                if let Some(pc) = self.class_decls.get(pname) {
                    for m in &pc.members {
                        if let ClassMember::Field(f) = m {
                            let ft = self.class_field_llvm_type(&f.typ)?;
                            fields.push((f.name.clone(), ft));
                            if Self::is_shared_container_ty(&f.typ) {
                                fields.push((
                                    Self::container_owner_field_name(&f.name),
                                    self.context.ptr_type(AddressSpace::default()).into(),
                                ));
                            }
                        }
                    }
                }
            }
        }
        for f in &field_decls {
            let ft = field_types
                .get(&f.name)
                .copied()
                .unwrap_or_else(|| self.context.ptr_type(AddressSpace::default()).into());
            fields.push((f.name.clone(), ft));
        }

        // Insert a skeleton class_info before compiling methods so that
        // this.field stores during method compilation can find the class.
        {
            let skeleton = ClassInfo {
                name: class_name.clone(),
                struct_type,
                fields: fields.clone(),
                method_names: self.class_vtable_names(class_decl),
                constructor: None,
                vtable_global: None,
                parent: class_decl.parent.as_ref().map(|t| t.name().to_string()),
                ifaces: class_decl
                    .ifaces
                    .iter()
                    .map(|t| t.name().to_string())
                    .collect(),
            };
            self.class_infos.insert(class_name.clone(), skeleton);
        }

        // Pre-declare all method signatures so a method body can call a
        // sibling method that appears later in the declaration order (e.g.
        // `Hash._toHex` calls `Hash._pow16`).
        for member in &class_decl.members {
            let method = match member {
                ClassMember::Method(m) | ClassMember::Constructor(m) => m,
                _ => continue,
            };
            let fn_name = format!("{}_{}", class_name, method.name);
            if self.module.get_function(&fn_name).is_some() {
                continue;
            }
            let i8_ptr_ty = self.context.ptr_type(AddressSpace::default());
            let mut params: Vec<inkwell::types::BasicMetadataTypeEnum<'ctx>> =
                vec![i8_ptr_ty.into()];
            for p in &method.params {
                // A leading `self` aliases the implicit `this`, not an argument.
                if p.name == "self" {
                    continue;
                }
                params.push(self.user_param_llvm_type(&p.typ)?.into());
            }
            let fn_type = match self.sig_ret_llvm_type(method.return_type.as_ref())? {
                Some(ret) => ret.fn_type(&params, false),
                None => self.context.void_type().fn_type(&params, false),
            };
            self.module.add_function(&fn_name, fn_type, None);
        }

        // Compile the constructor first and publish it in `class_infos` before
        // any method body runs: `new Class(...)` inside a method needs the
        // constructor to be discoverable while that method is still compiling.
        for member in &class_decl.members {
            if let ClassMember::Constructor(method) = member {
                let fn_val = self.compile_class_method(&class_name, method, &struct_type)?;
                if let Some(info) = self.class_infos.get_mut(&class_name) {
                    info.constructor = Some(fn_val);
                }
                constructor = Some(fn_val);
                break;
            }
        }

        // Compile methods (constructors already handled above).
        let mut method_functions: HashMap<String, FunctionValue<'ctx>> = HashMap::new();
        for member in &class_decl.members {
            match member {
                ClassMember::Method(method) => {
                    let fn_val = self.compile_class_method(&class_name, method, &struct_type)?;
                    method_functions.insert(method.name.clone(), fn_val);
                }
                ClassMember::Constructor(method) => {
                    let fn_val = constructor.unwrap();
                    method_functions.insert(method.name.clone(), fn_val);
                }
                _ => {}
            }
        }

        // Create the vtable. Order is prefix-stable: root-most ancestor
        // methods first, then this class's own new methods, so a virtual
        // call indexed through any static ancestor type lands on the
        // right slot. Overrides keep the ancestor's slot: `method_functions`
        // already holds this class's implementations, and the loops below
        // only fill names the class itself does not define.
        let mut all_method_names: Vec<String> = self.class_vtable_names(class_decl);
        let mut all_method_functions: HashMap<String, FunctionValue<'ctx>> = method_functions;
        let own_names: std::collections::HashSet<String> =
            method_names.iter().cloned().collect();
        let mut chain: Vec<String> = Vec::new();
        {
            let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut cur = class_decl.parent.as_ref().map(|t| t.name().to_string());
            while let Some(pname) = cur {
                if visited.contains(&pname) {
                    break;
                }
                visited.insert(pname.clone());
                chain.push(pname.clone());
                cur = self
                    .class_decls
                    .get(&pname)
                    .and_then(|cd| cd.parent.as_ref().map(|t| t.name().to_string()));
            }
        }
        for pname in chain.iter().rev() {
            // Prefer the parent's own compiled order (already
            // prefix-stable); fall back to its declaration order.
            let parent_order: Vec<String> = if let Some(pi) = self.class_infos.get(pname) {
                pi.method_names.clone()
            } else if let Some(pd) = self.class_decls.get(pname) {
                pd.members
                    .iter()
                    .filter_map(|m| match m {
                        ClassMember::Method(mm) => Some(mm.name.clone()),
                        _ => None,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            for mname in parent_order {
                // The slot always comes from the ancestor; only the
                // implementation is skipped when this class overrides it
                // (its own function value already won in the map).
                if !all_method_names.contains(&mname) {
                    all_method_names.push(mname.clone());
                }
                if !own_names.contains(&mname)
                    && !all_method_functions.contains_key(&mname)
                {
                    let fn_name = format!("{}_{}", pname, mname);
                    if let Some(f) = self.module.get_function(&fn_name) {
                        all_method_functions.insert(mname.clone(), f);
                    }
                }
            }
            // Declaration-order sweep for members the compiled order may
            // predate (keeps the set complete).
            if let Some(pd) = self.class_decls.get(pname) {
                for m in &pd.members {
                    if let ClassMember::Method(mm) = m {
                        if !all_method_names.contains(&mm.name) {
                            all_method_names.push(mm.name.clone());
                        }
                        if !own_names.contains(&mm.name)
                            && !all_method_functions.contains_key(&mm.name)
                        {
                            let fn_name = format!("{}_{}", pname, mm.name);
                            if let Some(f) = self.module.get_function(&fn_name) {
                                all_method_functions.insert(mm.name.clone(), f);
                            }
                        }
                    }
                }
            }
        }
        for n in &method_names {
            if !all_method_names.contains(n) {
                all_method_names.push(n.clone());
            }
        }
        let vtable_global = create_vtable_global(
            self.context,
            &self.module,
            &class_name,
            &all_method_names,
            &all_method_functions,
        );

        // Update class_info with the final vtable_global and constructor.
        let final_class_info = ClassInfo {
            name: class_name.clone(),
            struct_type,
            fields,
            method_names: all_method_names,
            constructor,
            vtable_global,
            parent: class_decl.parent.as_ref().map(|t| t.name().to_string()),
            ifaces: class_decl
                .ifaces
                .iter()
                .map(|t| t.name().to_string())
                .collect(),
        };

        self.class_infos.insert(class_name.clone(), final_class_info);
        self.classes_compiling.remove(&class_name);
        self.classes_compiled.insert(class_name);

        // Fill the interface tables now that every method body exists. The
        // provisional tables installed before method compilation were built
        // while later methods were still bodyless.
        let saved_block = self.builder.get_insert_block();
        let result = self.finalize_interface_vtables_for_class(class_decl);
        if let Some(block) = saved_block {
            self.builder.position_at_end(block);
        }
        result?;
        Ok(())
    }

    /// Compile a class on demand when its `ClassInfo` is not ready yet.
    ///
    /// A field access can name a class whose declaration comes later in the
    /// merged declaration order (or in another module loaded after the
    /// accessing class). `class_decls` already holds its declaration, so the
    /// layout and methods can be compiled right here instead of failing.
    pub(super) fn ensure_class_compiled(&mut self, name: &str) -> Result<(), String> {
        if self.class_infos.contains_key(name) || self.classes_compiled.contains(name) {
            return Ok(());
        }
        if self.classes_compiling.contains(name) {
            // Re-entrant request from inside this class's own body: nothing
            // more can be compiled until the outer frame finishes.
            return Ok(());
        }
        if let Some(decl) = self.class_decls.get(name).cloned() {
            self.compile_class_decl(&decl)?;
            self.compile_remaining_constructors(&decl)?;
        }
        Ok(())
    }

    /// Merge inherited interface defaults into each interface's info and
    /// install provisional interface vtables for every interface this class
    /// implements, directly or through `Interface extends` chains.
    fn prepare_interface_vtables_for_class(&mut self, class_decl: &ClassDecl) {
        // A derived interface's vtable holds its parents' methods, so its
        // default-method map must contain the parents' defaults too.
        let mut defaults: Vec<(String, String, FunctionValue<'ctx>)> = Vec::new();
        for decl in &self.interface_decls {
            if !self.interface_infos.contains_key(&decl.name) {
                continue;
            }
            let mut queue: Vec<String> = decl.parents.iter().map(|t| t.name().to_string()).collect();
            let mut seen = std::collections::HashSet::new();
            while let Some(parent) = queue.pop() {
                if !seen.insert(parent.clone()) {
                    continue;
                }
                if let Some(pd) = self.interface_decls.iter().find(|d| d.name == parent) {
                    for m in &pd.methods {
                        if m.body.is_none() {
                            continue;
                        }
                        if let Some(f) = self
                            .module
                            .get_function(&format!("{}_default_{}", parent, m.name))
                            .filter(|f| f.count_basic_blocks() > 0)
                        {
                            defaults.push((decl.name.clone(), m.name.clone(), f));
                        }
                    }
                    queue.extend(pd.parents.iter().map(|t| t.name().to_string()));
                }
            }
        }
        for (iface, method, f) in defaults {
            if let Some(info) = self.interface_infos.get_mut(&iface) {
                info.default_methods.entry(method).or_insert(f);
            }
        }

        let class_name = class_decl.name.clone();
        for iface in collect_transitive_interfaces(class_decl, &self.interface_decls) {
            let method_count = match self.interface_infos.get(&iface) {
                Some(info) => info.method_names.len(),
                None => continue,
            };
            let key = (iface.clone(), class_name.clone());
            if self.interface_vtables.contains_key(&key) {
                continue;
            }
            if let Some(vt) = pre_register_interface_vtable(
                self.context,
                &self.module,
                &class_name,
                &iface,
                method_count,
            ) {
                self.interface_vtables.insert(key, vt);
            }
        }
    }

    /// Rebuild this class's interface vtables (including inherited ones) with
    /// the real method bodies now that the whole class has compiled.
    ///
    /// The class's most-derived interface wins: `IntegralNumber` overrides
    /// `RationalNumber.numerator`, so a `RationalNumber` view of the same
    /// object must dispatch to the `IntegralNumber` body. Interfaces are
    /// therefore filled child-first and each clone is fed to its parents.
    fn finalize_interface_vtables_for_class(&mut self, class_decl: &ClassDecl) -> Result<(), String> {
        let iface_decls = self.interface_decls.clone();
        let order = collect_transitive_interfaces(class_decl, &iface_decls);
        let iface_args = class_iface_type_args(class_decl, &iface_decls);
        let class_name = class_decl.name.clone();

        let mut class_methods: HashMap<String, FunctionValue<'ctx>> = HashMap::new();
        for member in &class_decl.members {
            if let ClassMember::Method(m) | ClassMember::Constructor(m) = member {
                let fn_name = format!("{}_{}", class_name, m.name);
                if let Some(f) = self.module.get_function(&fn_name) {
                    class_methods.insert(m.name.clone(), f);
                }
            }
        }

        let mut effective: HashMap<String, FunctionValue<'ctx>> = HashMap::new();
        for iface in order.iter().rev() {
            let Some(info) = self.interface_infos.get(iface) else {
                continue;
            };
            let method_names = info.method_names.clone();
            let mut defaults = info.default_methods.clone();
            // A more-derived interface's implementation overrides this one's.
            for (m, f) in &effective {
                defaults.insert(m.clone(), *f);
            }
            if let Some(idecl) = iface_decls.iter().find(|d| d.name == *iface) {
                for sig in &idecl.methods {
                    let Some(body) = sig.body.as_ref() else {
                        continue;
                    };
                    if class_methods.contains_key(&sig.name) || effective.contains_key(&sig.name) {
                        continue;
                    }
                    let args = iface_args.get(iface).cloned().unwrap_or_default();
                    let specialized = iface_method_sig_for_class(idecl, &args, sig);
                    // Specializing an interface-returning default can build
                    // the same iterator family again (`enumerate` creates an
                    // `EnumeratedIterator<E>`), growing the type without bound.
                    // Specialize them only at the outermost level; nested
                    // classes keep the shared body.
                    if specialized
                        .return_type
                        .as_ref()
                        .is_some_and(|t| self.is_interface_ty(t))
                        && self.default_clone_depth > 0
                    {
                        continue;
                    }
                    let body = specialized.body.as_deref().unwrap_or(body);
                    self.default_clone_depth += 1;
                    let cloned = self.ensure_default_clone(&class_name, &specialized, body);
                    self.default_clone_depth -= 1;
                    let clone_fn = cloned?;
                    defaults.insert(sig.name.clone(), clone_fn);
                }
            }
            for (m, f) in &defaults {
                effective.entry(m.clone()).or_insert(*f);
            }
            if let Some(vt) = create_interface_vtable(
                self.context,
                &self.module,
                &class_name,
                iface,
                &method_names,
                &class_methods,
                &defaults,
            ) {
                self.interface_vtables
                    .insert((iface.clone(), class_name.clone()), vt);
            }
        }
        Ok(())
    }

    /// Compile a class method (or constructor).
    pub(super) fn compile_class_method(
        &mut self,
        class_name: &str,
        method: &crate::ast::MethodDecl,
        _struct_type: &inkwell::types::StructType<'ctx>,
    ) -> Result<FunctionValue<'ctx>, String> {
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let mut param_types: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
        // First parameter is always `this` (i8*); container params pass by slot pointer.
        param_types.push(i8_ptr.into());
        for p in &method.params {
            // Skip a Rust-style `self` receiver; it aliases `this` and is not
            // passed by callers (matching the bytecode compiler's arity).
            if p.name == "self" {
                continue;
            }
            let ty = self.user_param_llvm_type(&p.typ)?;
            param_types.push(ty.into());
        }
        let return_type = self.sig_ret_llvm_type(method.return_type.as_ref())?;
        let fn_type = match return_type {
            Some(ret) => ret.fn_type(&param_types, false),
            None => self.context.void_type().fn_type(&param_types, false),
        };

        let base_fn_name = format!("{}_{}", class_name, method.name);
        let arity = method.params.iter().filter(|p| p.name != "self").count() + 1; // includes `this`
        // Same name and arity can still be different overloads (e.g. an i32
        // vs a ptr parameter). Reusing the first one makes `this` an i32 and
        // panics, so disambiguate by the full LLVM signature. Prefer the
        // symbol the predeclaration pass already registered for this exact
        // signature: recomputing from module state can pick a different name
        // and leave the predeclared one as an unresolved external.
        let fn_name = match self
            .fn_overloads
            .get(&(base_fn_name.clone(), arity))
            .copied()
            .filter(|f| {
                f.get_type().print_to_string().to_string()
                    == fn_type.print_to_string().to_string()
            }) {
            Some(f) => f
                .get_name()
                .to_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|_| base_fn_name.clone()),
            None => super::LlvmBackend::overload_symbol(
                &self.module,
                &base_fn_name,
                arity,
                fn_type,
            ),
        };
        let fn_val = if let Some(existing) = self.module.get_function(&fn_name) {
            existing
        } else {
            self.module.add_function(&fn_name, fn_type, None)
        };
        self.fn_overloads.insert((base_fn_name.clone(), arity), fn_val);
        self.record_fn(fn_name.clone(), fn_val);

        // Create entry block. Save the caller's insert point: a method body
        // may trigger on-demand compilation of another class inside this one.
        let saved_ir_block = self.builder.get_insert_block();
        let entry = self.context.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);

        // Save locals and current_this.
        let saved_locals = std::mem::take(&mut self.locals);
        let saved_detached = std::mem::take(&mut self.detached_slots);
        // Alias slots belong to this method's entry block; never carry them
        // into the next function compiled.
        let saved_container_aliases = std::mem::take(&mut self.container_aliases);
        let saved_list_aliases = std::mem::take(&mut self.container_list_aliases);
        let saved_this = self.current_this;
        let saved_class_name = self.current_class_name.clone();
        let saved_ret_ty = self.current_ret_ty.clone();
        self.current_ret_ty = method.return_type.clone();

        // Set up `this` pointer.
        let this_param = fn_val
            .get_nth_param(0)
            .ok_or_else(|| format!("missing this param for {}", fn_name))?;
        let this_ptr = this_param.into_pointer_value();

        // Cast this to the struct pointer type for field access via GEP.
        let struct_ptr_type = self.context.ptr_type(AddressSpace::default());
        let struct_ptr = if this_ptr.get_type() != struct_ptr_type {
            self.builder
                .build_bit_cast(this_ptr, struct_ptr_type, "this.cast")
                .map_err(|e| format!("build_bit_cast this failed: {:?}", e))?
                .into_pointer_value()
        } else {
            this_ptr
        };

        self.current_this = Some(struct_ptr);
        self.current_class_name = Some(class_name.to_string());

        // Bind method parameters (skip `this` and a leading `self` receiver);
        // container params alias the caller. `self` resolves to `this` in the
        // body via `compile_identifier_load`.
        let mut llvm_param_index = 1u32;
        for p in method.params.iter() {
            if p.name == "self" {
                continue;
            }
            let param_val = fn_val
                .get_nth_param(llvm_param_index)
                .ok_or_else(|| format!("missing param {} for {}", p.name, fn_name))?;
            llvm_param_index += 1;
            self.bind_param(&p.name, &p.typ, param_val)?;
        }

        // Compile method body.
        for s in &method.body {
            self.compile_stmt(s)?;
        }

        // Add a default return if the current block has no terminator.
        if self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_terminator())
            .is_none()
        {
            match &method.return_type {
                Some(t) if !llvm_types::is_void(t) => {
                    let ty = self.sig_ret_llvm_type(Some(t))?.ok_or_else(|| {
                        format!("codegen: void return for '{}'", fn_name)
                    })?;
                    let zero: BasicValueEnum<'ctx> = match ty {
                        BasicTypeEnum::IntType(it) => it.const_int(0, false).into(),
                        BasicTypeEnum::FloatType(ft) => ft.const_float(0.0).into(),
                        BasicTypeEnum::PointerType(pt) => pt.const_null().into(),
                        BasicTypeEnum::StructType(st) => st.const_zero().into(),
                        BasicTypeEnum::ArrayType(at) => at.const_zero().into(),
                        BasicTypeEnum::VectorType(vt) => vt.const_zero().into(),
                        BasicTypeEnum::ScalableVectorType(vt) => vt.const_zero().into(),
                    };
                    self.builder
                        .build_return(Some(&zero))
                        .map_err(|e| format!("build_return zero failed: {:?}", e))?;
                }
                _ => {
                    self.builder
                        .build_return(None)
                        .map_err(|e| format!("build_return void failed: {:?}", e))?;
                }
            }
        }

        // Restore locals and this.
        self.locals = saved_locals;
        self.detached_slots = saved_detached;
        self.container_aliases = saved_container_aliases;
        self.container_list_aliases = saved_list_aliases;
        self.current_this = saved_this;
        self.current_class_name = saved_class_name;
        self.current_ret_ty = saved_ret_ty;
        if let Some(block) = saved_ir_block {
            self.builder.position_at_end(block);
        }

        Ok(fn_val)
    }

    /// Compile a per-class clone of an interface default method so calls on
    /// `this` inside the body resolve against the implementing class (the
    /// shared default only sees the interface). Clones are memoized by
    /// `Class_method` name; a default that calls itself resolves to the
    /// in-progress clone, matching recursive-method behavior.
    pub(super) fn ensure_default_clone(
        &mut self,
        class_name: &str,
        method_sig: &crate::ast::MethodSig,
        body: &[Stmt],
    ) -> Result<FunctionValue<'ctx>, String> {
        let fn_name = format!("{}_{}", class_name, method_sig.name);
        self.emit_method_body(&fn_name, class_name, method_sig, body)
    }

    /// Emit a method body under an explicit symbol name. Used by generic
    /// method specialization, where the symbol also encodes the deduced type
    /// arguments.
    pub(super) fn emit_method_body(
        &mut self,
        fn_name: &str,
        class_name: &str,
        method_sig: &crate::ast::MethodSig,
        body: &[Stmt],
    ) -> Result<FunctionValue<'ctx>, String> {
        // A prior aborted pass can leave a declaration behind. Reusing it
        // without a body would put a call into nowhere in the interface
        // vtable; fall through and emit the real body into it instead.
        if let Some(existing) = self.module.get_function(fn_name) {
            if existing.get_first_basic_block().is_some() {
                return Ok(existing);
            }
        }
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let mut param_types: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
        param_types.push(i8_ptr.into());
        for p in &method_sig.params {
            let ty = self
                .user_param_llvm_type(&p.typ)
                .map_err(|e| format!("param '{}' of '{}': {}", p.name, fn_name, e))?;
            param_types.push(ty.into());
        }
        let return_type = self.sig_ret_llvm_type(method_sig.return_type.as_ref())?;
        let fn_type = match return_type {
            Some(ret) => ret.fn_type(&param_types, false),
            None => self.context.void_type().fn_type(&param_types, false),
        };
        let fn_val = if let Some(existing) = self.module.get_function(fn_name) {
            existing
        } else {
            self.module.add_function(fn_name, fn_type, None)
        };
        self.record_fn(fn_name.to_string(), fn_val);

        let saved_ir_block = self.builder.get_insert_block();
        let entry = self.context.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);
        let saved_locals = std::mem::take(&mut self.locals);
        let saved_detached = std::mem::take(&mut self.detached_slots);
        let saved_container_aliases = std::mem::take(&mut self.container_aliases);
        let saved_list_aliases = std::mem::take(&mut self.container_list_aliases);
        let saved_this = self.current_this;
        let saved_class_name = self.current_class_name.clone();
        let saved_ret_ty = self.current_ret_ty.clone();
        self.current_ret_ty = method_sig.return_type.clone();

        let this_param = fn_val
            .get_nth_param(0)
            .ok_or_else(|| format!("missing this param for {}", fn_name))?;
        self.current_this = Some(this_param.into_pointer_value());
        self.current_class_name = Some(class_name.to_string());

        for (i, p) in method_sig.params.iter().enumerate() {
            let param_val = fn_val
                .get_nth_param((i + 1) as u32)
                .ok_or_else(|| format!("missing param {} for {}", i, fn_name))?;
            self.bind_param(&p.name, &p.typ, param_val)?;
        }

        // Compile the real body even when the signature retains type
        // parameters: generic types lower to opaque pointers, so a concrete
        // calling convention does exist. If a statement cannot be lowered the
        // error propagates; a silent empty vtable body would run the default
        // return here while the VM executes the real method body.
        for s in body {
            self.compile_stmt(s)?;
        }

        if self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_terminator())
            .is_none()
        {
            match &method_sig.return_type {
                Some(t) if !llvm_types::is_void(t) => {
                    let ty = self.sig_ret_llvm_type(Some(t))?.ok_or_else(|| {
                        format!("codegen: void return for '{}'", fn_name)
                    })?;
                    let zero: BasicValueEnum<'ctx> = match ty {
                        BasicTypeEnum::IntType(it) => it.const_int(0, false).into(),
                        BasicTypeEnum::FloatType(ft) => ft.const_float(0.0).into(),
                        BasicTypeEnum::PointerType(pt) => pt.const_null().into(),
                        BasicTypeEnum::StructType(st) => st.const_zero().into(),
                        BasicTypeEnum::ArrayType(at) => at.const_zero().into(),
                        BasicTypeEnum::VectorType(vt) => vt.const_zero().into(),
                        BasicTypeEnum::ScalableVectorType(vt) => vt.const_zero().into(),
                    };
                    self.builder
                        .build_return(Some(&zero))
                        .map_err(|e| format!("build_return zero failed: {:?}", e))?;
                }
                _ => {
                    self.builder
                        .build_return(None)
                        .map_err(|e| format!("build_return void failed: {:?}", e))?;
                }
            }
        }

        self.locals = saved_locals;
        self.detached_slots = saved_detached;
        self.container_aliases = saved_container_aliases;
        self.container_list_aliases = saved_list_aliases;
        self.current_this = saved_this;
        self.current_class_name = saved_class_name;
        self.current_ret_ty = saved_ret_ty;
        if let Some(block) = saved_ir_block {
            self.builder.position_at_end(block);
        }

        Ok(fn_val)
    }

    /// Emit a real default-method body into an already-declared shared
    /// interface function. Keeps every vtable entry linkable even when no
    /// implementing class is ever monomorphized.
    fn compile_default_method_body(
        &mut self,
        fn_val: &FunctionValue<'ctx>,
        method_sig: &crate::ast::MethodSig,
        iface_name: &str,
    ) -> Result<(), String> {
        if fn_val.get_first_basic_block().is_some() {
            return Ok(());
        }
        let body = match method_sig.body.as_ref() {
            Some(b) => b,
            None => return Err(format!("interface {}.{} has no default body", iface_name, method_sig.name)),
        };
        let saved_ir_block = self.builder.get_insert_block();
        let entry = self.context.append_basic_block(*fn_val, "entry");
        self.builder.position_at_end(entry);
        let saved_locals = std::mem::take(&mut self.locals);
        let saved_detached = std::mem::take(&mut self.detached_slots);
        let saved_container_aliases = std::mem::take(&mut self.container_aliases);
        let saved_list_aliases = std::mem::take(&mut self.container_list_aliases);
        let saved_this = self.current_this;
        let saved_class_name = self.current_class_name.clone();
        let saved_ret_ty = self.current_ret_ty.clone();
        self.current_ret_ty = method_sig.return_type.clone();
        let this_param = fn_val
            .get_nth_param(0)
            .ok_or_else(|| format!("missing this param for {}.{}", iface_name, method_sig.name))?;
        self.current_this = Some(this_param.into_pointer_value());
        self.current_class_name = Some(iface_name.to_string());
        for (i, p) in method_sig.params.iter().enumerate() {
            let param_val = fn_val
                .get_nth_param((i + 1) as u32)
                .ok_or_else(|| format!("missing param {} for {}.{}", i, iface_name, method_sig.name))?;
            self.bind_param(&p.name, &p.typ, param_val)?;
        }
        for s in body {
            self.compile_stmt(s)?;
        }
        if self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_terminator())
            .is_none()
        {
            match &method_sig.return_type {
                Some(t) if !llvm_types::is_void(t) => {
                    let ty = self.sig_ret_llvm_type(Some(t))?.ok_or_else(|| {
                        format!("codegen: void return for {}.{}", iface_name, method_sig.name)
                    })?;
                    let zero: BasicValueEnum<'ctx> = match ty {
                        BasicTypeEnum::IntType(it) => it.const_int(0, false).into(),
                        BasicTypeEnum::FloatType(ft) => ft.const_float(0.0).into(),
                        BasicTypeEnum::PointerType(pt) => pt.const_null().into(),
                        BasicTypeEnum::StructType(st) => st.const_zero().into(),
                        BasicTypeEnum::ArrayType(at) => at.const_zero().into(),
                        BasicTypeEnum::VectorType(vt) => vt.const_zero().into(),
                        BasicTypeEnum::ScalableVectorType(vt) => vt.const_zero().into(),
                    };
                    self.builder
                        .build_return(Some(&zero))
                        .map_err(|e| format!("build_return zero failed: {:?}", e))?;
                }
                _ => {
                    self.builder
                        .build_return(None)
                        .map_err(|e| format!("build_return void failed: {:?}", e))?;
                }
            }
        }
        self.locals = saved_locals;
        self.detached_slots = saved_detached;
        self.container_aliases = saved_container_aliases;
        self.container_list_aliases = saved_list_aliases;
        self.current_this = saved_this;
        self.current_class_name = saved_class_name;
        self.current_ret_ty = saved_ret_ty;
        if let Some(block) = saved_ir_block {
            self.builder.position_at_end(block);
        }
        Ok(())
    }

    /// Compile an interface declaration: register interface info, compile
    /// default methods, and build the fat pointer type.
    pub(super) fn compile_interface_decl(&mut self, iface_decl: &InterfaceDecl) -> Result<(), String> {
        let iface_name = iface_decl.name.clone();
        // Retain the declaration so monomorphized classes can clone its
        // default method bodies when building their interface vtables.
        if !self.interface_decls.iter().any(|d| d.name == iface_name) {
            self.interface_decls.push(iface_decl.clone());
        }
        let fat_ptr_type = build_interface_fat_ptr_type(self.context);

        // Collect method names.
        let mut method_names: Vec<String> = Vec::new();
        let mut default_methods: HashMap<String, FunctionValue<'ctx>> = HashMap::new();

        for method_sig in &iface_decl.methods {
            method_names.push(method_sig.name.clone());
            self.iface_method_sigs.insert(
                (iface_name.clone(), method_sig.name.clone()),
                IfaceMethodSig {
                    params: method_sig.params.iter().map(|p| p.typ.clone()).collect(),
                    ret: method_sig.return_type.clone(),
                },
            );

            // Compile default method body if present.
            if method_sig.body.is_some() {
                let i8_ptr = self.context.ptr_type(AddressSpace::default());
                let mut param_types: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
                param_types.push(i8_ptr.into());
                for p in &method_sig.params {
                    let ty = self.user_param_llvm_type(&p.typ)?;
                    param_types.push(ty.into());
                }
                let return_type =
                    self.sig_ret_llvm_type(method_sig.return_type.as_ref())?;
                let fn_type = match return_type {
                    Some(ret) => ret.fn_type(&param_types, false),
                    None => self.context.void_type().fn_type(&param_types, false),
                };

                let fn_name = format!("{}_default_{}", iface_name, method_sig.name);
                // Reuse a prior declaration instead of creating a second,
                // suffixed symbol that would dangle without a body.
                let fn_val = match self.module.get_function(&fn_name) {
                    Some(existing) => existing,
                    None => self.module.add_function(&fn_name, fn_type, None),
                };
                self.record_fn(fn_name.clone(), fn_val);

                // Compile the real default body into this shared function.
                // Vtable construction only accepts entries with code; leaving
                // this headless caused LNK1120 for generic implementers whose
                // per-class clones were never instantiated.
                self.compile_default_method_body(&fn_val, method_sig, iface_name.as_str())?;
                default_methods.insert(method_sig.name.clone(), fn_val);
            }
        }
        // An interface inherits its parents' methods into the same vtable: a
        // call through `List` must find `insert` declared by a parent
        // interface. Names are sorted when the vtable is created, so the
        // merge order does not affect slot layout.
        let mut queue: Vec<String> = iface_decl.parents.iter().map(|t| t.name().to_string()).collect();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        while let Some(parent) = queue.pop() {
            if !seen.insert(parent.clone()) {
                continue;
            }
            let parent_decl = self
                .interface_decls
                .iter()
                .find(|d| d.name == parent)
                .cloned();
            let Some(pd) = parent_decl else { continue };
            for ms in &pd.methods {
                if !method_names.iter().any(|m| m == &ms.name) {
                    method_names.push(ms.name.clone());
                }
                self.iface_method_sigs
                    .entry((iface_name.clone(), ms.name.clone()))
                    .or_insert(IfaceMethodSig {
                        params: ms.params.iter().map(|p| p.typ.clone()).collect(),
                        ret: ms.return_type.clone(),
                    });
            }
            for p in &pd.parents {
                queue.push(p.name().to_string());
            }
        }

        let iface_info = InterfaceInfo {
            name: iface_name.clone(),
            fat_ptr_type,
            method_names: method_names.clone(),
            default_methods,
            vtable_type: None,
        };

        self.interface_infos.insert(iface_name, iface_info);
        Ok(())
    }
}

/// Type arguments a class supplies for each interface it implements,
/// directly or through an interface's `extends` chain, keyed by bare
/// interface name.
pub(super) fn class_iface_type_args(
    class_decl: &ClassDecl,
    iface_decls: &[InterfaceDecl],
) -> HashMap<String, Vec<Type>> {
    use crate::bytecode::compiler::Compiler as BcCompiler;
    let mut out: HashMap<String, Vec<Type>> = HashMap::new();
    for t in &class_decl.ifaces {
        out.insert(t.name().to_string(), t.params().to_vec());
    }
    loop {
        let mut changed = false;
        for d in iface_decls {
            let Some(args) = out.get(&d.name).cloned() else {
                continue;
            };
            if args.len() != d.type_params.len() {
                continue;
            }
            let map: HashMap<String, Type> = d
                .type_params
                .iter()
                .map(|tp| tp.name.clone())
                .zip(args)
                .collect();
            for parent in &d.parents {
                let resolved = BcCompiler::substitute_type(parent, &map);
                let key = resolved.name().to_string();
                if let std::collections::hash_map::Entry::Vacant(e) = out.entry(key) {
                    e.insert(resolved.params().to_vec());
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    out
}

/// Substitute an interface's type parameters in a default-method signature
/// and body with the arguments the implementing class supplies, so the
/// per-class clone has the concrete types its body actually produces.
pub(super) fn iface_method_sig_for_class(
    idecl: &InterfaceDecl,
    args: &[Type],
    sig: &crate::ast::MethodSig,
) -> crate::ast::MethodSig {
    use crate::bytecode::compiler::Compiler as BcCompiler;
    if args.len() != idecl.type_params.len() {
        return sig.clone();
    }
    let map: HashMap<String, Type> = idecl
        .type_params
        .iter()
        .map(|tp| tp.name.clone())
        .zip(args.iter().cloned())
        .collect();
    crate::ast::MethodSig {
        name: sig.name.clone(),
        params: sig
            .params
            .iter()
            .map(|p| crate::ast::Param {
                name: p.name.clone(),
                typ: BcCompiler::substitute_type(&p.typ, &map),
            })
            .collect(),
        return_type: sig
            .return_type
            .as_ref()
            .map(|t| BcCompiler::substitute_type(t, &map)),
        body: sig.body.as_ref().map(|b| {
            b.iter()
                .map(|s| BcCompiler::substitute_stmt(s, &map))
                .collect()
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Declaration;

    fn parse_program(source: &str) -> crate::ast::Program {
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        crate::parser::parse(tokens).expect("parse")
    }

    #[test]
    fn iterator_style_default_methods_all_have_linkable_bodies() {
        let source = r#"
            interface IteratorLike<E> {
                fn next(): E;
                fn hasNext(): bool;
                fn count(): int {
                    var c: int = 0;
                    while (this.hasNext()) {
                        this.next();
                        c = c + 1;
                    }
                    return c;
                }
                fn last(): E {
                    var v: E = null;
                    while (this.hasNext()) {
                        v = this.next();
                    }
                    return v;
                }
                fn sum(): double {
                    var total: double = 0.0;
                    while (this.hasNext()) {
                        let item: E = this.next();
                        total = total + (item as double);
                    }
                    return total;
                }
            }
        "#;
        let program = parse_program(source);
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "iterator_defaults");
        backend.declare_natives();
        let iface = program
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Interface(i) => Some(i),
                _ => None,
            })
            .expect("interface");
        backend
            .compile_interface_decl(iface)
            .expect("compile interface");

        let info = backend
            .interface_infos
            .get("IteratorLike")
            .expect("interface info");
        for name in ["count", "last", "sum"] {
            let f = info
                .default_methods
                .get(name)
                .unwrap_or_else(|| panic!("default method {}", name));
            assert!(f.count_basic_blocks() > 0, "{} has no body", name);
            assert!(
                f.get_first_basic_block()
                    .and_then(|b| b.get_terminator())
                    .is_some(),
                "{} has no terminator",
                name
            );
        }

        // No `IteratorLike_default_*` symbol may reach the linker without a
        // definition; that was the LNK1120 source.
        let mut seen = 0;
        for f in backend.module.get_functions() {
            let name = f.get_name().to_str().unwrap_or("");
            if name.starts_with("IteratorLike_default_") {
                seen += 1;
                assert!(f.count_basic_blocks() > 0, "{} is bodyless", name);
            }
        }
        assert_eq!(seen, 3, "expected three default method bodies");
    }

    #[test]
    fn interface_typed_field_uses_fat_pointer() {
        let source = r#"
            interface Sink { fn put(x: int): void; }
            class Box implements Sink {
                private Sink inner;
                public fn init(s: Sink) { this.inner = s; }
                public fn put(x: int): void { this.inner.put(x); }
            }
            public fn main(): void {}
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let ast = crate::parser::parse(tokens).expect("parse");
        let program = crate::analyzer::analyze(&ast).unwrap_or(ast);
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "iface_field");
        backend.declare_natives();
        let ir = backend
            .compile_program_to_ir_text(&program, std::path::Path::new("."))
            .expect("compile");
        // vtable pointer + interface fat pointer {object, vtable}
        assert!(
            ir.contains("getelementptr inbounds nuw { ptr, { ptr, ptr } }"),
            "{}",
            ir
        );
    }
}
