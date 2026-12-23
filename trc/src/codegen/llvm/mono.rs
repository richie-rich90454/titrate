// Monomorphization for generic classes and functions

use super::{fn_sig_has_type_param, LlvmBackend};
use std::collections::HashMap;
use crate::ast::{ClassDecl, ClassMember, Type};

/// Replace every still-unresolved generic type parameter with the dynamic
/// `Variant` type. Generic method/function templates that are compiled but not
/// monomorphized run with their type parameters erased, so `Variant` is the
/// concrete representation their calls must target.
pub(super) fn erase_type_params_to_variant(ty: &Type) -> Type {
    match ty {
        Type::Named { name, params } => {
            if params.is_empty()
                && name.len() == 1
                && name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
            {
                return Type::simple("Variant");
            }
            Type::Named {
                name: name.clone(),
                params: params.iter().map(erase_type_params_to_variant).collect(),
            }
        }
        Type::Ref(inner) => Type::Ref(Box::new(erase_type_params_to_variant(inner))),
        Type::MutRef(inner) => Type::MutRef(Box::new(erase_type_params_to_variant(inner))),
        Type::Tuple(items) => {
            Type::Tuple(items.iter().map(erase_type_params_to_variant).collect())
        }
    }
}

impl<'ctx> LlvmBackend<'ctx> {
    // -----------------------------------------------------------------------
    // Monomorphization for generic classes and functions.
    // -----------------------------------------------------------------------

    /// Find a generic class declaration by bare or module-suffixed name.
    pub(super) fn find_generic_class_decl(&self, base: &str) -> Option<(String, ClassDecl)> {
        if let Some(d) = self.class_decls.get(base) {
            if !d.type_params.is_empty() {
                return Some((base.to_string(), d.clone()));
            }
        }
        let suffix = format!(".{}", base);
        self.class_decls
            .iter()
            .find(|(k, d)| !d.type_params.is_empty() && k.ends_with(&suffix))
            .map(|(k, d)| (k.clone(), d.clone()))
            .or_else(|| {
                // A module-qualified reference (`M.Box`) names the same bare
                // declaration as an unqualified one.
                let bare = base.rsplit(['.', ':']).next()?;
                let d = self.class_decls.get(bare)?;
                (!d.type_params.is_empty()).then(|| (bare.to_string(), d.clone()))
            })
    }

    /// Substitute a generic method's return type for a concrete receiver
    /// without compiling anything. Used by inference paths before the
    /// specialization is ensured.
    pub(super) fn generic_method_return(&self, recv_ty: &Type, method: &str) -> Option<Type> {
        let base = recv_ty.name();
        let (_, decl) = self.find_generic_class_decl(base)?;
        if decl.type_params.len() != recv_ty.params().len() {
            return None;
        }
        let map: std::collections::HashMap<String, Type> = decl
            .type_params
            .iter()
            .map(|tp| tp.name.clone())
            .zip(recv_ty.params().iter().cloned())
            .collect();
        for member in &decl.members {
            match member {
                crate::ast::ClassMember::Method(m) if m.name == method => {
                    return m.return_type.as_ref().map(|t| {
                        crate::bytecode::compiler::Compiler::substitute_type(t, &map)
                    });
                }
                _ => {}
            }
        }
        None
    }

    /// Collect type-parameter names left unresolved in a specialized class's
    /// method signature (e.g. `U` in `Optional<int>.map`).
    pub(super) fn unresolved_method_type_params(
        &self,
        class_name: &str,
        method: &str,
    ) -> Vec<String> {
        fn collect(ty: &Type, out: &mut Vec<String>) {
            match ty {
                Type::Named { name, params } => {
                    if name.len() == 1
                        && name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && !out.contains(name)
                    {
                        out.push(name.clone());
                    }
                    for p in params {
                        collect(p, out);
                    }
                }
                Type::Ref(inner) | Type::MutRef(inner) => collect(inner, out),
                Type::Tuple(elements) => {
                    for e in elements {
                        collect(e, out);
                    }
                }
            }
        }
        let Some(decl) = self.class_decls.get(class_name) else {
            return Vec::new();
        };
        let Some(m) = decl.members.iter().find_map(|member| match member {
            ClassMember::Method(m) if m.name == method => Some(m),
            ClassMember::Constructor(m) if method == "init" => Some(m),
            _ => None,
        }) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for p in &m.params {
            collect(&p.typ, &mut out);
        }
        if let Some(ret) = &m.return_type {
            collect(ret, &mut out);
        }
        out
    }

    /// Compile a method whose signature retains type parameters, substituting
    /// the types deduced at a concrete call site. Returns the specialized
    /// function and its concrete parameter types.
    pub(super) fn instantiate_llvm_method(
        &mut self,
        class_name: &str,
        method: &str,
        names: &[String],
        bound: &[Type],
    ) -> Result<Option<(inkwell::values::FunctionValue<'ctx>, Vec<Type>)>, String> {
        use crate::bytecode::compiler::Compiler as BcCompiler;
        if names.len() != bound.len() {
            return Ok(None);
        }
        let Some(decl) = self.class_decls.get(class_name).cloned() else {
            return Ok(None);
        };
        let Some(m) = decl.members.iter().find_map(|member| match member {
            ClassMember::Method(m) if m.name == method => Some(m),
            ClassMember::Constructor(m) if method == "init" => Some(m),
            _ => None,
        }) else {
            return Ok(None);
        };
        let map: std::collections::HashMap<String, Type> = names
            .iter()
            .cloned()
            .zip(bound.iter().cloned())
            .collect();
        let fn_name = BcCompiler::mangle_name(&format!("{}_{}", class_name, method), bound);
        if self.mono_cache.contains(&fn_name) || self.mono_active.contains(&fn_name) {
            let existing = self.module.get_function(&fn_name).filter(|f| f.get_first_basic_block().is_some());
            if let Some(f) = existing {
                let params = m
                    .params
                    .iter()
                    .map(|p| BcCompiler::substitute_type(&p.typ, &map))
                    .collect();
                return Ok(Some((f, params)));
            }
            return Ok(None);
        }
        let param_decls: Vec<crate::ast::Param> = m
            .params
            .iter()
            .map(|p| crate::ast::Param {
                name: p.name.clone(),
                typ: BcCompiler::substitute_type(&p.typ, &map),
            })
            .collect();
        let params: Vec<Type> = param_decls.iter().map(|p| p.typ.clone()).collect();
        let return_type = m.return_type.as_ref().map(|t| BcCompiler::substitute_type(t, &map));
        let body: Vec<crate::ast::Stmt> = m
            .body
            .iter()
            .map(|s| BcCompiler::substitute_stmt(s, &map))
            .collect();
        let sig = crate::ast::MethodSig {
            name: method.to_string(),
            params: param_decls,
            return_type,
            body: None,
        };
        self.mono_active.insert(fn_name.clone());
        let saved_block = self.builder.get_insert_block();
        let result = self.emit_method_body(&fn_name, class_name, &sig, &body);
        if let Some(block) = saved_block {
            self.builder.position_at_end(block);
        }
        self.mono_active.remove(&fn_name);
        let f = result?;
        self.mono_cache.insert(fn_name);
        Ok(Some((f, params)))
    }

    /// Pure name resolution for a possibly-generic class type: returns the
    /// mangled name without compiling anything. Used by inference paths.
    pub(super) fn mono_mangled_for(&self, ty: &Type) -> Option<String> {
        use crate::bytecode::compiler::Compiler as BcCompiler;
        let base = ty.name();
        if ty.params().is_empty() {
            return None;
        }
        if base == "ArrayList" || base == "HashMap" || base == "array" {
            return None;
        }
        let (key, decl) = self.find_generic_class_decl(base)?;
        if decl.type_params.len() != ty.params().len() {
            return None;
        }
        Some(BcCompiler::mangle_name(&key, ty.params()))
    }

    /// Instantiate a generic class with concrete type arguments: substitute
    /// members, register under the mangled name, and compile. Returns the
    /// mangled name. Results are cached; nesting is depth-bounded.
    pub(super) fn instantiate_llvm_class(&mut self, base: &str, args: &[Type]) -> Result<String, String> {
        use crate::bytecode::compiler::Compiler as BcCompiler;
        let (_, decl) = self.find_generic_class_decl(base).ok_or_else(|| {
            format!("codegen: generic class '{}' not found", base)
        })?;
        if args.len() != decl.type_params.len() {
            return Err(format!(
                "codegen: generic class '{}' expects {} type argument(s), got {}",
                base,
                decl.type_params.len(),
                args.len()
            ));
        }
        if args.iter().any(fn_sig_has_type_param) {
            return Err(format!(
                "codegen: cannot instantiate generic class '{}' with unresolved type arguments",
                base
            ));
        }
        let map: std::collections::HashMap<String, Type> = decl
            .type_params
            .iter()
            .map(|tp| tp.name.clone())
            .zip(args.iter().cloned())
            .collect();
        {
            let checker = BcCompiler::new();
            for tp in &decl.type_params {
                if let Some(c) = &tp.constraint {
                    if let Some(concrete) = map.get(&tp.name) {
                        checker.check_constraint(concrete, c)?;
                    }
                }
            }
        }
        let mangled = BcCompiler::mangle_name(&decl.name, args);
        if self.mono_cache.contains(&mangled) {
            return Ok(mangled);
        }
        if self.mono_active.contains(&mangled) {
            // Re-entrant use while its own members compile (e.g. `clone`
            // constructing the same instantiation). Only hand out the name
            // once the struct skeleton is registered; a `new` through a name
            // with no layout would allocate nothing and call into a
            // declaration that has no code.
            if self.class_infos.contains_key(&mangled) {
                return Ok(mangled);
            }
            return Err(format!(
                "codegen: generic class '{}' re-entered before its layout was registered",
                mangled
            ));
        }
        if self.mono_depth >= 32 {
            return Err(format!(
                "codegen: monomorphization too deep for '{}' (cyclic generic instantiation?)",
                mangled
            ));
        }
        self.mono_depth += 1;
        let result = self.instantiate_llvm_class_inner(&decl, &map, &mangled);
        self.mono_depth -= 1;
        if result.is_ok() {
            self.mono_cache.insert(mangled.clone());
        }
        // Keep the specialization active until it is fully cached: interface
        // default clones are compiled at the end of the inner pass and may
        // re-enter this same instantiation. Releasing the guard before the
        // cache entry exists would start a second, duplicate instantiation.
        self.mono_active.remove(&mangled);
        result?;
        Ok(mangled)
    }

    /// Substitute, register, and compile one specialization. The parent (if
    /// generic) is instantiated first so field layout and super calls see a
    /// complete struct.
    pub(super) fn instantiate_llvm_class_inner(
        &mut self,
        decl: &ClassDecl,
        map: &std::collections::HashMap<String, Type>,
        mangled: &str,
    ) -> Result<(), String> {
        use crate::bytecode::compiler::Compiler as BcCompiler;
        let members: Vec<ClassMember> = decl
            .members
            .iter()
            .map(|m| BcCompiler::substitute_class_member(m, map))
            .collect();
        let parent = decl
            .parent
            .as_ref()
            .map(|t| BcCompiler::substitute_type(t, map));
        let ifaces: Vec<Type> = decl
            .ifaces
            .iter()
            .map(|t| BcCompiler::substitute_type(t, map))
            .collect();
        // Instantiate a generic parent first so its struct exists for field
        // layout; then rewrite the link to the mangled name.
        let parent = match parent {
            Some(p) if !p.params().is_empty() => {
                let resolved = self.instantiate_llvm_class(p.name(), p.params())?;
                Some(Type::generic(&resolved, vec![]))
            }
            other => other,
        };
        let specialized = ClassDecl {
            name: mangled.to_string(),
            type_params: vec![],
            parent,
            ifaces,
            members,
            span: decl.span,
        };
        self.mono_active.insert(mangled.to_string());
        // Save the caller's emission state: compiling methods moves the
        // builder all over the module.
        let saved_block = self.builder.get_insert_block();
        let saved_locals = self.locals.clone();
        let saved_this = self.current_this;
        let saved_class_name = self.current_class_name.clone();
        let saved_ret_ty = self.current_ret_ty.clone();
        self.class_decls
            .insert(mangled.to_string(), specialized.clone());
        let mut methods = HashMap::new();
        for member in &specialized.members {
            if let ClassMember::Method(m) | ClassMember::Constructor(m) = member {
                let ret = m
                    .return_type
                    .clone()
                    .unwrap_or_else(|| Type::simple("void"));
                methods.insert(m.name.clone(), ret);
            }
        }
        self.class_method_returns
            .insert(mangled.to_string(), methods);
        // A method that still names its own type parameters (`U` in
        // `Optional<T>.map`) has no valid erased body: its generic return is
        // emitted as a bare scalar, which cannot satisfy a `Variant` ABI. The
        // call-site path (`instantiate_llvm_method`) recompiles it with the
        // deduced concrete types instead, so skip compiling the erased copy.
        let retained_methods: Vec<String> = specialized
            .members
            .iter()
            .filter_map(|member| match member {
                ClassMember::Method(m)
                    if !self.unresolved_method_type_params(mangled, &m.name).is_empty() =>
                {
                    Some(m.name.clone())
                }
                _ => None,
            })
            .collect();
        let to_compile = if retained_methods.is_empty() {
            specialized.clone()
        } else {
            let mut decl = specialized.clone();
            decl.members.retain(|member| match member {
                ClassMember::Method(m) => !retained_methods.contains(&m.name),
                _ => true,
            });
            decl
        };
        self.predeclare_class_method_overloads(&to_compile)?;
        let result = self.compile_class_decl(&to_compile).and_then(|_| {
            self.compile_remaining_constructors(&to_compile)
        });
        self.locals = saved_locals;
        self.current_this = saved_this;
        self.current_class_name = saved_class_name;
        self.current_ret_ty = saved_ret_ty;
        if let Some(block) = saved_block {
            self.builder.position_at_end(block);
        }
        result.and_then(|_| {
            // Clone to release the borrow on `self` before we take `&mut self`
            // for vtable construction (which may clone default bodies). The
            // real interface declarations carry the default method bodies
            // that `ensure_default_clone` compiles into this specialization.
            let iface_decls = self.interface_decls.clone();
            self.build_interface_vtables_for_class(&specialized, &iface_decls)
        })
    }

    /// Unify one formal parameter type against an actual argument type,
    /// binding generic parameters into `bound`. Concrete mismatches are
    /// ignored here (downstream coercion or errors handle them); only
    /// conflicting bindings fail.
    pub(super) fn unify_type_arg(
        formal: &Type,
        actual: &Type,
        params: &[String],
        bound: &mut std::collections::HashMap<String, Type>,
    ) -> bool {
        if let Type::Named { name, params: fp } = formal {
            if fp.is_empty()
                && name.len() == 1
                && name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && params.iter().any(|p| p == name)
            {
                if let Some(prev) = bound.get(name) {
                    return prev == actual;
                }
                bound.insert(name.clone(), actual.clone());
                return true;
            }
            if let Type::Named {
                name: aname,
                params: aparams,
            } = actual
            {
                if name == aname && fp.len() == aparams.len() {
                    return fp
                        .iter()
                        .zip(aparams.iter())
                        .all(|(f, a)| Self::unify_type_arg(f, a, params, bound));
                }
            }
            return true;
        }
        match (formal, actual) {
            (Type::Ref(f), Type::Ref(a)) | (Type::MutRef(f), Type::MutRef(a)) => {
                Self::unify_type_arg(f, a, params, bound)
            }
            (Type::Tuple(fs), Type::Tuple(ats)) => {
                fs.len() == ats.len()
                    && fs
                        .iter()
                        .zip(ats.iter())
                        .all(|(f, a)| Self::unify_type_arg(f, a, params, bound))
            }
            _ => true,
        }
    }

    /// Deduce concrete type arguments for generic parameters from call
    /// arguments. Returns None when any parameter stays unbound.
    pub(super) fn deduce_type_args(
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
        params.iter().map(|p| bound.get(p).cloned()).collect()
    }

    /// Like [`Self::deduce_type_args`], but every still-unbound parameter
    /// defaults to the dynamic `Variant` type. Used for generic code compiled
    /// but never executed (its concrete specialization recompiles the body).
    /// A genuine type conflict still returns `None`: silently picking one side
    /// would shadow a correctly typed overload.
    pub(super) fn deduce_type_args_with_defaults(
        formals: &[Type],
        actuals: &[Type],
        params: &[String],
    ) -> Option<Vec<Type>> {
        // Only a call from generic code (an argument still named `T`/`U`)
        // or a call whose formal/actual outer types cannot unify at all needs
        // the default; a concrete argument list that failed to bind a
        // same-shaped parameter is a real mismatch and must keep falling
        // through to typed resolution.
        fn unresolved(t: &Type) -> bool {
            match t {
                Type::Named { name, params } => {
                    (name.len() == 1
                        && name.chars().all(|c| c.is_ascii_uppercase()))
                        || params.iter().any(unresolved)
                }
                Type::Ref(inner) | Type::MutRef(inner) => unresolved(inner),
                Type::Tuple(items) => items.iter().any(unresolved),
            }
        }
        // A formal `HashMap<K, V>` matched against an actual `ArrayList<int>`
        // binds nothing: this happens in a generic function's dead branch
        // (`if (obj is HashMap)` where the specialization is ArrayList). The
        // call is compiled but never executed, so default the remaining
        // parameters to Variant to keep the IR well-formed.
        fn mentions_param(t: &Type, params: &[String]) -> bool {
            match t {
                Type::Named { name, params: ps } => {
                    params.iter().any(|p| p == name) || ps.iter().any(|p| mentions_param(p, params))
                }
                Type::Ref(inner) | Type::MutRef(inner) => mentions_param(inner, params),
                Type::Tuple(items) => items.iter().any(|i| mentions_param(i, params)),
            }
        }
        fn outer_mismatch(formal: &Type, actual: &Type) -> bool {
            match (formal, actual) {
                (Type::Named { name: f, .. }, Type::Named { name: a, .. }) => f != a,
                _ => false,
            }
        }
        let needs_default = actuals.iter().any(unresolved)
            || formals
                .iter()
                .zip(actuals.iter())
                .any(|(f, a)| outer_mismatch(f, a) && mentions_param(f, params));
        if !needs_default {
            return None;
        }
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

    /// Instantiate a generic top-level function with concrete type arguments.
    /// Returns the mangled name. Results are cached; nesting is bounded.
    ///
    /// `preferred` is the overload index chosen at the call site. Same-name
    /// generics from different modules are distinct specializations, so their
    /// mangled names carry the overload index when the name/arity is ambiguous.
    pub(super) fn instantiate_llvm_function_at(
        &mut self,
        base: &str,
        args: &[Type],
        arity: usize,
        preferred: Option<usize>,
    ) -> Result<String, String> {
        use crate::bytecode::compiler::Compiler as BcCompiler;
        let overloads = self.generic_fn_decls.get(base).cloned().ok_or_else(|| {
            format!("codegen: generic function '{}' not found", base)
        })?;
        let selected = preferred
            .filter(|i| *i < overloads.len() && overloads[*i].params.len() == arity)
            .or_else(|| overloads.iter().position(|d| d.params.len() == arity))
            .unwrap_or(0);
        let decl = overloads
            .get(selected)
            .cloned()
            .ok_or_else(|| format!("codegen: generic function '{}' not found", base))?;
        let type_param_names: Vec<String> =
            decl.type_params.iter().map(|tp| tp.name.clone()).collect();
        if args.len() != type_param_names.len() {
            return Err(format!(
                "codegen: generic function '{}' expects {} type argument(s), got {}",
                base,
                type_param_names.len(),
                args.len()
            ));
        }
        let map: std::collections::HashMap<String, Type> = type_param_names
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        {
            let checker = BcCompiler::new();
            for tp in &decl.type_params {
                if let Some(c) = &tp.constraint {
                    if let Some(concrete) = map.get(&tp.name) {
                        checker.check_constraint(concrete, c)?;
                    }
                }
            }
        }
        let same_arity = overloads.iter().filter(|d| d.params.len() == arity).count();        let mangled = if same_arity > 1 {
            // Distinct modules export the same generic name/arity: the
            // overload index keeps their specializations from sharing a body.
            format!(
                "{}_g{}_a{}",
                BcCompiler::mangle_name(base, args),
                selected,
                arity
            )
        } else {
            format!("{}_a{}", BcCompiler::mangle_name(base, args), arity)
        };
        if self.mono_cache.contains(&mangled) {
            return Ok(mangled);
        }
        if self.mono_active.contains(&mangled) {
            // Recursive generic calls need the specialization's symbol, but
            // only hand it out when a body is actually in progress. A bare
            // declaration has no code to call and would become an access
            // violation at runtime.
            if self
                .module
                .get_function(&mangled)
                .and_then(|f| f.get_first_basic_block())
                .is_some()
            {
                return Ok(mangled);
            }
            return Err(format!(
                "codegen: generic function '{}' re-entered before its body was emitted",
                mangled
            ));
        }
        if self.mono_depth >= 32 {
            return Err(format!(
                "codegen: monomorphization too deep for '{}' (cyclic generic instantiation?)",
                mangled
            ));
        }
        self.mono_depth += 1;
        let specialized_params: Vec<crate::ast::Param> = decl
            .params
            .iter()
            .map(|p| crate::ast::Param {
                name: p.name.clone(),
                typ: BcCompiler::substitute_type(&p.typ, &map),
            })
            .collect();
        let specialized_return_type = decl
            .return_type
            .as_ref()
            .map(|t| BcCompiler::substitute_type(t, &map));
        let specialized_body: Vec<crate::ast::Stmt> = decl
            .body
            .iter()
            .map(|s| BcCompiler::substitute_stmt(s, &map))
            .collect();
        let specialized = crate::ast::FnDecl {
            access: decl.access.clone(),
            name: mangled.clone(),
            type_params: vec![],
            params: specialized_params,
            is_async: decl.is_async,
            return_type: specialized_return_type,
            body: specialized_body,
            sugar: decl.sugar,
            where_clause: vec![],
            span: decl.span,
        };
        self.mono_active.insert(mangled.clone());
        self.function_decls
            .insert(mangled.clone(), specialized.clone());
        let saved_block = self.builder.get_insert_block();
        let saved_locals = self.locals.clone();
        let saved_this = self.current_this;
        let saved_class_name = self.current_class_name.clone();
        let saved_ret_ty = self.current_ret_ty.clone();
        let result = self.compile_function(&specialized);
        self.locals = saved_locals;
        self.current_this = saved_this;
        self.current_class_name = saved_class_name;
        self.current_ret_ty = saved_ret_ty;
        if let Some(block) = saved_block {
            self.builder.position_at_end(block);
        }
        self.mono_active.remove(&mangled);
        self.mono_depth -= 1;
        if result.is_ok() {
            self.mono_cache.insert(mangled.clone());
        }
        result?;
        Ok(mangled)
    }

    /// Collect single-uppercase-letter type parameter names mentioned in a type.
    fn collect_type_param_names(ty: &Type, out: &mut Vec<String>) {
        match ty {
            Type::Named { name, params } => {
                if params.is_empty()
                    && name.len() == 1
                    && name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                    && !out.contains(name)
                {
                    out.push(name.clone());
                }
                for p in params {
                    Self::collect_type_param_names(p, out);
                }
            }
            Type::Ref(inner) | Type::MutRef(inner) => Self::collect_type_param_names(inner, out),
            Type::Tuple(items) => {
                for item in items {
                    Self::collect_type_param_names(item, out);
                }
            }
        }
    }

    /// Call-site type of an argument for type deduction. A closure literal is
    /// inferred as the bare `fn`, losing its signature, so rebuild
    /// `fn(params): ret` from the literal itself.
    fn call_arg_type(&self, arg: &crate::ast::Expr) -> Type {
        match arg {
            crate::ast::Expr::Closure {
                params,
                return_type,
                ..
            } => Type::Named {
                name: "fn".to_string(),
                params: params
                    .iter()
                    .map(|(_, t)| t.clone())
                    .chain(std::iter::once(return_type.clone()))
                    .collect(),
            },
            _ => self.infer_expr_type(arg),
        }
    }

    /// Emit (or reuse) a specialization of an interface default method for a
    /// concrete implementing class and concrete method type arguments.
    fn instantiate_interface_default(
        &mut self,
        class_name: &str,
        sig: &crate::ast::MethodSig,
        names: &[String],
        bound: &[Type],
    ) -> Result<Option<(inkwell::values::FunctionValue<'ctx>, Vec<Type>)>, String> {
        use crate::bytecode::compiler::Compiler as BcCompiler;
        if names.len() != bound.len() {
            return Ok(None);
        }
        let map: HashMap<String, Type> =
            names.iter().cloned().zip(bound.iter().cloned()).collect();
        let base = format!("{}_ifacedef_{}", class_name, sig.name);
        let fn_name = BcCompiler::mangle_name(&base, bound);
        let params: Vec<Type> = sig
            .params
            .iter()
            .map(|p| BcCompiler::substitute_type(&p.typ, &map))
            .collect();
        if self.mono_cache.contains(&fn_name) {
            return Ok(self
                .module
                .get_function(&fn_name)
                .filter(|f| f.get_first_basic_block().is_some())
                .map(|f| (f, params)));
        }
        if self.mono_active.contains(&fn_name) {
            return Ok(None);
        }
        let body = match sig.body.as_ref() {
            Some(b) => b,
            None => return Ok(None),
        };
        let param_decls: Vec<crate::ast::Param> = sig
            .params
            .iter()
            .map(|p| crate::ast::Param {
                name: p.name.clone(),
                typ: BcCompiler::substitute_type(&p.typ, &map),
            })
            .collect();
        let return_type = sig
            .return_type
            .as_ref()
            .map(|t| BcCompiler::substitute_type(t, &map));
        let specialized_body: Vec<crate::ast::Stmt> = body
            .iter()
            .map(|s| BcCompiler::substitute_stmt(s, &map))
            .collect();
        let msig = crate::ast::MethodSig {
            name: sig.name.clone(),
            params: param_decls,
            return_type,
            body: None,
        };
        self.mono_active.insert(fn_name.clone());
        let saved_block = self.builder.get_insert_block();
        let result = self.emit_method_body(&fn_name, class_name, &msig, &specialized_body);
        if let Some(block) = saved_block {
            self.builder.position_at_end(block);
        }
        self.mono_active.remove(&fn_name);
        let f = result?;
        self.mono_cache.insert(fn_name);
        Ok(Some((f, params)))
    }

    /// Specialize a call to a generic interface default method at the call
    /// site, when the erased `ptr` ABI would truncate a two-word argument (a
    /// closure fat pair) to its first word.
    ///
    /// The default is emitted once per (interface, class) with erased `ptr`
    /// parameters, so a closure bound to `U` loses its capture word at the
    /// call and the returned value is rebuilt as `{ trampoline, null }`. When
    /// the method type arguments can be deduced from the call and one of them
    /// is a function type, dispatch directly to a concrete clone whose
    /// parameter really is the fat pair. This matches the VM, which passes
    /// the whole dynamic value through `U`.
    pub(super) fn try_specialize_interface_default_call(
        &mut self,
        init: &crate::ast::Expr,
    ) -> Result<Option<inkwell::values::BasicValueEnum<'ctx>>, String> {
        let crate::ast::Expr::Call(callee, args, explicit_type_args, _) = init else {
            return Ok(None);
        };
        let crate::ast::Expr::MemberAccess(recv, method, _) = &**callee else {
            return Ok(None);
        };
        // Only a plain receiver keeps this rewrite side-effect free when a
        // later check declines it.
        if !matches!(&**recv, crate::ast::Expr::Identifier(..)) {
            return Ok(None);
        }
        let recv_ty = self.infer_expr_type(recv);
        if !self.is_interface_ty(&recv_ty) {
            return Ok(None);
        }
        let iface_name = recv_ty.name().to_string();
        let Some(idecl) = self
            .interface_decls
            .iter()
            .find(|d| d.name == iface_name)
            .cloned()
        else {
            return Ok(None);
        };
        let Some(sig) = idecl
            .methods
            .iter()
            .find(|m| m.name == *method && m.body.is_some())
            .cloned()
        else {
            return Ok(None);
        };
        let mut names = Vec::new();
        for p in &sig.params {
            Self::collect_type_param_names(&p.typ, &mut names);
        }
        if let Some(ret) = &sig.return_type {
            Self::collect_type_param_names(ret, &mut names);
        }
        if names.is_empty() {
            return Ok(None);
        }
        let bound = if explicit_type_args.len() == names.len() {
            explicit_type_args.to_vec()
        } else {
            let formals: Vec<Type> = sig.params.iter().map(|p| p.typ.clone()).collect();
            let actuals: Vec<Type> = args.iter().map(|a| self.call_arg_type(a)).collect();
            match Self::deduce_type_args(&formals, &actuals, &names) {
                Some(b) => b,
                None => return Ok(None),
            }
        };
        // Only a two-word type argument is miscompiled by the erased ABI.
        if !bound.iter().any(|t| t.name() == "fn") || bound.iter().any(fn_sig_has_type_param) {
            return Ok(None);
        }
        // The receiver's concrete class is not carried by the interface type.
        // Use the sole implementation registered for this interface; with
        // several, keep the vtable path (which is correct, only ABI-erased).
        // shortcut: one implementation is assumed when the vtable holds only
        // one; with several the call stays erased and a closure argument can
        // still be truncated. Upgrade by carrying the receiver's class.
        let mut impls: Vec<String> = self
            .interface_vtables
            .keys()
            .filter(|(i, _)| i == &iface_name)
            .map(|(_, c)| c.clone())
            .collect();
        impls.sort();
        impls.dedup();
        if impls.len() != 1 {
            return Ok(None);
        }
        let class_name = impls.remove(0);
        let Some(class_decl) = self.class_decls.get(&class_name) else {
            return Ok(None);
        };
        if !class_decl.type_params.is_empty()
            || class_decl.members.iter().any(|m| {
                matches!(m, ClassMember::Method(md) if md.name == *method)
            })
        {
            return Ok(None);
        }
        let Some((f, params)) =
            self.instantiate_interface_default(&class_name, &sig, &names, &bound)?
        else {
            return Ok(None);
        };
        let recv_val = self.compile_expr(recv)?;
        let obj_ptr = match recv_val {
            inkwell::values::BasicValueEnum::StructValue(sv)
                if sv.get_type().count_fields() == 2 =>
            {
                match self
                    .builder
                    .build_extract_value(sv, 0, "ifacedef.obj")
                    .map_err(|e| format!("extract interface object failed: {:?}", e))?
                {
                    inkwell::values::BasicValueEnum::PointerValue(p) => p,
                    _ => return Ok(None),
                }
            }
            inkwell::values::BasicValueEnum::PointerValue(p) => p,
            _ => return Ok(None),
        };
        let arg_vals = self.build_this_call_args(f, Some(&params), args)?;
        let value =
            super::vtable::emit_direct_call(self.context, &self.builder, f, obj_ptr, &arg_vals)?;
        Ok(Some(value))
    }

    /// Resolve a possibly-generic class type to its compiled name,
    /// instantiating on demand. Builtins and concrete types pass through.
    pub(super) fn resolve_mono_class(&mut self, ty: &Type) -> Result<String, String> {
        let base = ty.name().to_string();
        // `Self` in an interface default method refers to the implementing class.
        if base == "Self" {
            if let Some(cls) = self.current_class_name.clone() {
                return Ok(cls);
            }
        }
        if ty.params().is_empty() {
            // A bare generic name (`WeakRef`, `Optional`) is the erased view of
            // its specialization: instantiate it with Variant so method
            // dispatch reaches the compiled class instead of a name that has
            // no methods.
            if let Some((_, decl)) = self.find_generic_class_decl(&base) {
                let args = vec![Type::simple("Variant"); decl.type_params.len()];
                return self.instantiate_llvm_class(&base, &args);
            }
            return Ok(base);
        }
        if base == "ArrayList" || base == "HashMap" || base == "array" {
            return Ok(base);
        }
        // Generic default methods (compiled with unresolved type parameters)
        // can still contain `new Generic<T>(...)`. Erase the unresolved
        // parameters to Variant and instantiate: leaving the name opaque yields
        // a class with no layout/vtable, and interface dispatch then hits an
        // unreachable (test_iterator/test_functools crashed there).
        if ty.params().iter().any(fn_sig_has_type_param) {
            if self.find_generic_class_decl(&base).is_some() {
                let erased: Vec<Type> = ty
                    .params()
                    .iter()
                    .map(|p| {
                        if fn_sig_has_type_param(p) {
                            Type::simple("Variant")
                        } else {
                            p.clone()
                        }
                    })
                    .collect();
                return self.instantiate_llvm_class(&base, &erased);
            }
            return Ok(base);
        }
        match self.find_generic_class_decl(&base) {
            Some(_) => self.instantiate_llvm_class(&base, ty.params()),
            None => Ok(base),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Declaration;
    use crate::codegen::llvm::compile_to_ir_text;

    fn parse_program(source: &str) -> crate::ast::Program {
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        crate::parser::parse(tokens).expect("parse")
    }

    fn mangled_foo_int() -> String {
        format!(
            "{}_a1",
            crate::bytecode::compiler::Compiler::mangle_name("foo", &[Type::simple("int")])
        )
    }

    fn backend_with_generic_foo<'ctx>(
        context: &'ctx inkwell::context::Context,
    ) -> LlvmBackend<'ctx> {
        let program = parse_program(
            "public fn foo<T>(x: T): T { return x; } \
             public fn main(): void {}",
        );
        let mut backend = LlvmBackend::new(context, "test");
        for decl in &program.declarations {
            if let Declaration::Function(f) = decl {
                if !f.type_params.is_empty() {
                    backend
                        .generic_fn_decls
                        .entry(f.name.clone())
                        .or_default()
                        .push(f.clone());
                }
            }
        }
        backend
    }

    /// A member-style call to a generic top-level function from inside a
    /// generic class (`self.zipMap(other, f)`) must prepend the implicit
    /// receiver, otherwise the specialization is emitted with 3 parameters
    /// but called with 2 (`zipMap__double_a2`: expects 3 args, got 2).
    #[test]
    fn generic_specialization_call_arity_matches_signature() {
        let source = r#"
            public fn zipMap<T>(a: Box<T>, other: Box<T>, f: fn(T, T): T): Box<T> {
                return new Box<T>(f(a.value, other.value));
            }

            public class Box<T> {
                public T value;
                public fn init(v: T) { this.value = v; }
                public fn operator+(self, other: Box<T>): Box<T> {
                    return self.zipMap(other, fn(a: T, b: T): T => a);
                }
            }

            public fn main(): void {
                let b = new Box<double>(1.0);
                let c = b + b;
            }
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let ast = crate::parser::parse(tokens).expect("parse");
        let typed = crate::analyzer::analyze(&ast).expect("analyze");
        let ir = compile_to_ir_text(&typed, std::path::Path::new("."))
            .expect("implicit-receiver generic call must match the specialization arity");
        assert!(
            ir.contains("zipMap__double_a3"),
            "specialization must carry the declared 3-argument arity:\n{}",
            ir
        );
    }

    #[test]
    fn raw_generic_receiver_resolves_to_variant_specialization() {
        let source = r#"
            public class Box<T> {
                public T value;
                public fn init(v: T) { this.value = v; }
                public fn get(): T { return this.value; }
            }
            public fn peek(b: Box): void {
                b.get();
            }
            public fn main(): void {}
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let ast = crate::parser::parse(tokens).expect("parse");
        let typed = crate::analyzer::analyze(&ast).expect("analyze");
        let ir = compile_to_ir_text(&typed, std::path::Path::new(".")).expect("compile");
        assert!(
            ir.contains("Box__Variant"),
            "a bare generic receiver must resolve to its erased specialization:\n{}",
            ir
        );
    }

    #[test]
    fn reentrant_specialization_without_a_body_is_rejected() {        let context = inkwell::context::Context::create();
        let mut backend = backend_with_generic_foo(&context);
        let mangled = mangled_foo_int();
        backend.mono_active.insert(mangled.clone());
        let err = backend
            .instantiate_llvm_function_at("foo", &[Type::simple("int")], 1, None)
            .expect_err("a body-less in-progress specialization must not be handed out");
        assert!(err.contains("before its body was emitted"));
    }

    #[test]
    fn reentrant_specialization_with_a_body_is_reused() {
        let context = inkwell::context::Context::create();
        let mut backend = backend_with_generic_foo(&context);
        let mangled = mangled_foo_int();
        let i32_ty = context.i32_type();
        let fn_ty = i32_ty.fn_type(&[i32_ty.into()], false);
        let fn_val = backend.module.add_function(&mangled, fn_ty, None);
        context.append_basic_block(fn_val, "entry");
        backend.mono_active.insert(mangled.clone());
        let resolved = backend
            .instantiate_llvm_function_at("foo", &[Type::simple("int")], 1, None)
            .expect("an in-progress specialization with a body is safe to call");
        assert_eq!(resolved, mangled);
    }

    #[test]
    fn specialized_class_gets_interface_default_clone_with_code() {
        let source = r#"
            interface Tag {
                fn label(): string { return "tag"; }
            }
            public class Box<T> implements Tag {
                public T value;
                public fn init(v: T) { this.value = v; }
            }
            public fn main(): void {
                let b = new Box<int>(1);
            }
        "#;
        let program = parse_program(source);
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "test");
        backend.declare_natives();
        for decl in &program.declarations {
            if let Declaration::Interface(i) = decl {
                backend.compile_interface_decl(i).expect("compile interface");
            }
        }
        for decl in &program.declarations {
            if let Declaration::Class(c) = decl {
                backend.class_decls.insert(c.name.clone(), c.clone());
            }
        }
        let main = program
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Function(f) if f.name == "main" => Some(f),
                _ => None,
            })
            .expect("main");
        backend.compile_main(main).expect("compile main");
        let clone = backend
            .module
            .get_function("Box__int_label")
            .expect("specialized interface default clone");
        assert!(
            clone.count_basic_blocks() > 0,
            "interface default clone must carry a real body"
        );
        assert!(
            backend
                .interface_vtables
                .contains_key(&("Tag".to_string(), "Box__int".to_string())),
            "specialized class must get an interface vtable"
        );
        let shared = backend
            .module
            .get_function("Tag_default_label")
            .expect("shared default");
        assert!(shared.count_basic_blocks() > 0, "shared default is bodyless");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("@Box__int_label"),
            "interface vtable must point at the per-class clone:\n{}",
            ir
        );
    }

    /// A generic function's dead branch may call another generic with a
    /// parameter of the wrong container type (`if (obj is HashMap)` in a
    /// function specialized to `ArrayList`). Deduction binds nothing; the
    /// remaining parameters must default to Variant so the code still compiles.
    #[test]
    fn deduce_defaults_when_formal_and_actual_container_differ() {
        let formals = vec![Type::generic(
            "HashMap",
            vec![Type::simple("K"), Type::simple("V")],
        )];
        let actuals = vec![Type::generic("ArrayList", vec![Type::simple("int")])];
        let params = vec!["K".to_string(), "V".to_string()];
        let got = LlvmBackend::deduce_type_args_with_defaults(&formals, &actuals, &params);
        assert_eq!(
            got,
            Some(vec![Type::simple("Variant"), Type::simple("Variant")])
        );
        // A concrete mismatch that binds nothing but is not a container
        // mismatch still stays unresolved.
        assert_eq!(
            LlvmBackend::deduce_type_args_with_defaults(
                &[Type::simple("int")],
                &[Type::simple("string")],
                &["T".to_string()],
            ),
            None
        );
    }
}
