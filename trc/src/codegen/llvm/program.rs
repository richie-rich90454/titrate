// Program assembly, modules, and object emission

use super::enum_codegen::{compile_enum_decl};
use super::classes::{class_iface_type_args, iface_method_sig_for_class};
use super::types as llvm_types;
use super::vtable::{create_interface_vtable};
use super::target_wrappers;
use super::LlvmBackend;
use crate::ast::{ClassDecl, ClassMember, Declaration, FnDecl, InterfaceDecl, Program, Type};
use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::targets::{CodeModel, FileType, RelocMode, Target, TargetMachine};
use inkwell::types::{BasicType, BasicTypeEnum};
use inkwell::values::{BasicValueEnum, FunctionValue, IntValue, PointerValue};
use inkwell::AddressSpace;
use inkwell::OptimizationLevel;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Declarations plus the parallel module tables: file stems, module identities
/// and each module's direct imports.
type LoadedDeclarations = (
    Vec<Declaration>,
    Vec<String>,
    Vec<String>,
    HashMap<String, Vec<String>>,
);

impl<'ctx> LlvmBackend<'ctx> {
    /// Record a non-fatal overload-ambiguity warning. The message is always
    /// retained in `overload_warnings` (tests and tooling can inspect it), so a
    /// declaration-order winner is never chosen silently. Printing to stderr is
    /// opt-in because the stdlib intentionally defines many same-name wrappers
    /// across modules; printing each one would drown every compile in noise.
    fn warn_overload(&mut self, message: String) {
        if std::env::var_os("TITRATE_DIAGNOSE_OVERLOADS").is_some() {
            eprintln!("warning: {}", message);
        }
        self.overload_warnings.push(message);
    }

    /// Stash a generic declaration for on-demand monomorphization. Two distinct
    /// declarations with the same name and arity are indistinguishable at a
    /// bare call site, so diagnose the ambiguity instead of silently keeping
    /// whichever was declared first.
    fn register_generic_decl(&mut self, f: &FnDecl) {
        let arity = f.params.len();
        if let Some(first) = self
            .generic_fn_decls
            .get(&f.name)
            .and_then(|overloads| overloads.iter().find(|d| d.params.len() == arity))
            .filter(|d| *d != f)
        {
            let warning = format!(
                "codegen: ambiguous generic overload '{}' with arity {}: declarations at {} and {} share the same name/arity; specialization uses the declaration at {}",
                f.name, arity, first.span, f.span, first.span,
            );
            self.warn_overload(warning);
        }
        self.generic_fn_decls
            .entry(f.name.clone())
            .or_default()
            .push(f.clone());
    }

    /// Predeclare every class-method overload under its final LLVM symbol and
    /// register it in `fn_overloads`. Method bodies compile in declaration
    /// order, so a call to a later overload would otherwise bind to the first
    /// same-named symbol and fail the arity check. Generic specializations
    /// call this from monomorphization before their class body is compiled.
    pub(super) fn predeclare_class_method_overloads(
        &mut self,
        class_decl: &ClassDecl,
    ) -> Result<(), String> {
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        for member in &class_decl.members {
            let method = match member {
                ClassMember::Method(m) | ClassMember::Constructor(m) => m,
                _ => continue,
            };
            let base = format!("{}_{}", class_decl.name, method.name);
            let arity = method.params.iter().filter(|p| p.name != "self").count() + 1;
            let mut params: Vec<inkwell::types::BasicMetadataTypeEnum<'ctx>> =
                vec![i8_ptr.into()];
            for p in &method.params {
                if p.name != "self" {
                    params.push(self.user_param_llvm_type(&p.typ)?.into());
                }
            }
            let fn_type = match self.sig_ret_llvm_type(method.return_type.as_ref())? {
                Some(ret) => ret.fn_type(&params, false),
                None => self.context.void_type().fn_type(&params, false),
            };
            let llvm_name =
                super::LlvmBackend::overload_symbol(&self.module, &base, arity, fn_type);
            if self.module.get_function(&llvm_name).is_none() {
                self.module.add_function(&llvm_name, fn_type, None);
            }
            if let Some(f) = self.module.get_function(&llvm_name) {
                self.fn_overloads.insert((base, arity), f);
            }
        }
        Ok(())
    }

    /// Compile constructor overloads after the first one. `compile_class_decl`
    /// only lowers the first constructor, leaving later declarations as
    /// bodyless symbols that fail to link when a `new` call selects them.
    pub(super) fn compile_remaining_constructors(
        &mut self,
        class_decl: &ClassDecl,
    ) -> Result<(), String> {
        let class_name = class_decl.name.as_str();
        let struct_type = match self.class_infos.get(class_name) {
            Some(info) => info.struct_type,
            None => return Ok(()),
        };
        let mut seen_first = false;
        for member in &class_decl.members {
            let method = match member {
                ClassMember::Constructor(m) => m,
                _ => continue,
            };
            if !seen_first {
                seen_first = true;
                continue;
            }
            let base = format!("{}_{}", class_name, method.name);
            let arity = method.params.iter().filter(|p| p.name != "self").count() + 1;
            let already_compiled = self
                .fn_overloads
                .get(&(base.clone(), arity))
                .copied()
                .or_else(|| self.module.get_function(&format!("{}__a{}", base, arity)))
                .is_some_and(|f| f.get_first_basic_block().is_some());
            if !already_compiled {
                self.compile_class_method(class_name, method, &struct_type)?;
            }
        }
        Ok(())
    }

    /// Compile a non-generic top-level function.
    /// Declare a user function in the LLVM module, mangling overloads that
    /// share a name but differ in signature. Safe to call repeatedly.
    pub(super) fn declare_user_function(
        &mut self,
        fn_decl: &FnDecl,
    ) -> Result<FunctionValue<'ctx>, String> {
        // The predeclare pass and compile_function see the same declaration;
        // return the symbol assigned on first sight instead of appending a
        // second function body to it.
        if let Some((_, sym)) = self.fn_decl_symbols.iter().find(|(d, _)| d == fn_decl) {
            if let Some(f) = self.module.get_function(sym) {
                return Ok(f);
            }
        }

        let mut param_types: Vec<inkwell::types::BasicMetadataTypeEnum> = Vec::new();
        for p in &fn_decl.params {
            let ty = self.user_param_llvm_type(&p.typ)?;
            param_types.push(ty.into());
        }
        let return_type = self.sig_ret_llvm_type(fn_decl.return_type.as_ref())?;
        let fn_type = match return_type {
            Some(ret) => ret.fn_type(&param_types, false),
            None => self.context.void_type().fn_type(&param_types, false),
        };

        let arity = fn_decl.params.len();
        let base_name = fn_decl.name.as_str();
        let type_key = Self::fn_type_key(
            &fn_decl.params.iter().map(|p| p.typ.clone()).collect::<Vec<_>>(),
        );
        let mut llvm_name = match self.module.get_function(base_name) {
            Some(existing)
                if existing.get_type().get_param_types() != param_types
                    || existing.get_type().get_return_type() != fn_type.get_return_type() =>
            {
                if existing.get_type().get_param_types().len() != arity {
                    format!("{}__a{}", base_name, arity)
                } else {
                    format!("{}__t{}", base_name, type_key.join("_"))
                }
            }
            _ => base_name.to_string(),
        };
        // Same-name, same-signature declarations from different modules (e.g.
        // `log` in Math and MathCompat) would otherwise share one LLVM symbol.
        // compile_function then appends a second entry block; if the first body
        // is a wrapper that forwards by bare name, that block calls itself.
        if self.fn_decl_symbols.iter().any(|(_, s)| s == &llvm_name) {
            let mut n = 2;
            loop {
                let candidate = format!("{}__d{}", base_name, n);
                if !self.fn_decl_symbols.iter().any(|(_, s)| s == &candidate) {
                    llvm_name = candidate;
                    break;
                }
                n += 1;
            }
        }
        let fn_val = if let Some(existing) = self.module.get_function(&llvm_name) {
            existing
        } else {
            // A declaration has no body yet; internal linkage is only legal on
            // definitions. compile_function makes this internal once the body
            // exists, keeping names like `exp`/`log` out of the linker's table.
            self.module
                .add_function(&llvm_name, fn_type, Some(inkwell::module::Linkage::External))
        };
        // LLVM may rename the symbol (e.g. a module-level `var _facility`
        // already owns that name). Record the actual name so later lookups find
        // this declaration instead of creating a second, bodyless one.
        let actual_name = fn_val
            .get_name()
            .to_str()
            .unwrap_or(&llvm_name)
            .to_string();
        self.fn_decl_symbols
            .push((fn_decl.clone(), actual_name.clone()));
        self.fn_overloads
            .entry((base_name.to_string(), arity))
            .or_insert(fn_val);
        // First wins: a later same-name/same-signature declaration (the
        // `__d2` duplicate) must not replace the original symbol in the bare
        // name lookup table. A wrapper that forwards by bare name would
        // otherwise resolve to itself and recurse forever. Two DISTINCT
        // declarations competing for one key are ambiguous, though: warn so
        // the declaration-order winner is never a silent choice.
        let typed_key = (base_name.to_string(), type_key);
        if let Some(winner) = self.fn_typed.get(&typed_key).copied() {
            let winner_sym = winner.get_name().to_str().unwrap_or("").to_string();
            let winner_desc = self
                .fn_decl_symbols
                .iter()
                .find(|(_, sym)| sym == &winner_sym)
                .map(|(d, sym)| format!("'{}' at {} (symbol '{}')", d.name, d.span, sym))
                .unwrap_or_else(|| format!("symbol '{}'", winner_sym));
            let warning = format!(
                "codegen: ambiguous overload '{}' with parameter types [{}]: declaration at {} shares a bare-name lookup key with {}; bare-name calls resolve to the first declaration",
                fn_decl.name,
                typed_key.1.join(", "),
                fn_decl.span,
                winner_desc,
            );
            self.warn_overload(warning);
        } else {
            self.fn_typed.insert(typed_key, fn_val);
        }
        self.record_fn(actual_name, fn_val);
        if !self.functions.contains_key(base_name) {
            self.record_fn(base_name.to_string(), fn_val);
        }
        Ok(fn_val)
    }

    pub(super) fn compile_function(&mut self, fn_decl: &FnDecl) -> Result<FunctionValue<'ctx>, String> {
        // Don't compile main here; it's handled separately.
        if fn_decl.name == "main" {
            return self.compile_main(fn_decl);
        }

        let fn_val = self.declare_user_function(fn_decl)?;

        // A duplicate declaration can resolve to a symbol that already has a
        // body (the exact-declaration short-circuit in declare_user_function).
        // Appending a second entry block would leave dead blocks whose calls
        // target the same function, yielding a self-recursive wrapper.
        if fn_val.get_first_basic_block().is_some() {
            return Ok(fn_val);
        }
        // Declarations start external (LLVM rejects internal declarations with
        // no body); now that a body is about to be emitted, hide the symbol.
        fn_val.set_linkage(inkwell::module::Linkage::Internal);

        // Apply release-mode optimization hints (alwaysinline + fastcc for
        // small internal functions). Titrate functions are private by
        // default; only `public fn main` is treated as external.
        let is_external = fn_decl.name == "main";
        self.apply_release_attrs(fn_val, fn_decl.body.len(), is_external);

        // Create entry block.
        let entry = self.context.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);

        // Save and clear locals.
        let saved_locals = std::mem::take(&mut self.locals);
        let saved_detached = std::mem::take(&mut self.detached_slots);
        // Container aliases belong to the function being compiled: their slots
        // live in its entry block. Carrying them into the next function would
        // reference another function's values.
        let saved_container_aliases = std::mem::take(&mut self.container_aliases);
        let saved_list_aliases = std::mem::take(&mut self.container_list_aliases);
        // Catch handlers belong to the function being compiled. A generic
        // function instantiated from inside a caller's `try` must not branch
        // to that caller's catch block: exceptions cross function boundaries
        // through the throw flag, not a cross-function branch.
        let saved_catch_stack = std::mem::take(&mut self.catch_stack);
        let saved_ret_ty = self.current_ret_ty.clone();
        let saved_tco = self.tco_trampoline.take();
        self.current_ret_ty = fn_decl.return_type.clone();

        // Allocate space for parameters and store them (container params
        // alias the caller's slot).
        for (i, p) in fn_decl.params.iter().enumerate() {
            let param_val = fn_val
                .get_nth_param(i as u32)
                .ok_or_else(|| format!("missing param {} for {}", i, fn_decl.name))?;
            self.bind_param(&p.name, &p.typ, param_val)?;
        }

        // Set up a compiler-level trampoline for self-recursive direct tail
        // calls. Every parameter must have a private entry-block alloca: a
        // shared container param aliases the caller's slot and cannot be
        // rebound, so those functions keep the LLVM tail-hint path instead.
        let can_trampoline = fn_decl.params.iter().all(|p| {
            self.locals
                .get(p.name.as_str())
                .is_some_and(|local| !local.shared)
        });
        if can_trampoline {
            let loop_block = self.context.append_basic_block(fn_val, "tco.body");
            self.builder
                .build_unconditional_branch(loop_block)
                .map_err(|e| format!("build_br tco.body failed: {:?}", e))?;
            self.builder.position_at_end(loop_block);
            let param_slots = fn_decl
                .params
                .iter()
                .map(|p| {
                    self.locals
                        .get(p.name.as_str())
                        .map(|l| l.ptr)
                        .ok_or_else(|| format!("missing param slot {} for {}", p.name, fn_decl.name))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let param_types = fn_decl.params.iter().map(|p| p.typ.clone()).collect();
            self.tco_trampoline = Some(super::TcoTrampoline {
                current_fn: fn_val,
                loop_block,
                param_slots,
                param_types,
            });
        }

        // Compile body.
        for s in &fn_decl.body {
            self.compile_stmt(s)?;
        }

        // Add a default return if the current block has no terminator.
        if self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_terminator())
            .is_none()
        {
            // Always return void for void functions, regardless of what the body produced.
            let is_void_fn = fn_decl
                .return_type
                .as_ref()
                .map(llvm_types::is_void)
                .unwrap_or(true);
            if is_void_fn {
                self.builder
                    .build_return(None)
                    .map_err(|e| format!("build_return void failed: {:?}", e))?;
            } else {
                match &fn_decl.return_type {
                    Some(t) => {
                        let ty = self.sig_ret_llvm_type(Some(t))?.ok_or_else(|| {
                            format!("codegen: void return for '{}'", fn_decl.name)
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
                    None => {
                        self.builder
                            .build_return(None)
                            .map_err(|e| format!("build_return void failed: {:?}", e))?;
                    }
                }
            }
        }

        // Restore locals.
        self.locals = saved_locals;
        self.detached_slots = saved_detached;
        self.container_aliases = saved_container_aliases;
        self.container_list_aliases = saved_list_aliases;
        self.catch_stack = saved_catch_stack;
        self.current_ret_ty = saved_ret_ty;
        self.tco_trampoline = saved_tco;

        Ok(fn_val)
    }

    /// Compile the `main` function. The Titrate `main` returns `void`, but we
    /// emit a C-style `int main()` that returns 0.
    pub(super) fn compile_main(&mut self, fn_decl: &FnDecl) -> Result<FunctionValue<'ctx>, String> {
        let i32_type = self.context.i32_type();
        let main_fn_type = i32_type.fn_type(&[], false);
        let main_fn = self.module.add_function("main", main_fn_type, None);
        self.record_fn("main".to_string(), main_fn);
        let entry = self.context.append_basic_block(main_fn, "entry");
        self.builder.position_at_end(entry);

        // Reset locals for this function scope.
        let saved_locals = std::mem::take(&mut self.locals);
        let saved_detached = std::mem::take(&mut self.detached_slots);
        let saved_container_aliases = std::mem::take(&mut self.container_aliases);
        let saved_list_aliases = std::mem::take(&mut self.container_list_aliases);
        let saved_ret_ty = self.current_ret_ty.clone();
        self.current_ret_ty = None;

        self.init_globals()?;

        for stmt in &fn_decl.body {
            self.compile_stmt(stmt)?;
        }

        // Return 0, unless the body already ended with a terminator (an early
        // `return;` in main).
        if self
            .builder
            .get_insert_block()
            .and_then(|b| b.get_terminator())
            .is_none()
        {
            let zero = i32_type.const_int(0, false);
            self.builder
                .build_return(Some(&zero))
                .map_err(|e| format!("build_return failed: {:?}", e))?;
        }

        self.locals = saved_locals;
        self.detached_slots = saved_detached;
        self.container_aliases = saved_container_aliases;
        self.container_list_aliases = saved_list_aliases;
        self.current_ret_ty = saved_ret_ty;

        Ok(main_fn)
    }

    /// Compile the whole program: find `main`, emit IR, verify, and write the
    /// object file.
    ///
    /// `root_dir` is used to resolve imports. Imported modules are parsed,
    /// analysed, and their declarations are merged into the program before
    /// codegen so that classes like `Regex` from `import tt::regex::Regex`
    /// are available.
    /// Resolve an import path like `["tt", "lang", "String"]` to a `.tr` file,
    /// searching `root_dir`, `root_dir/lib/`, and the `lib/` of every ancestor.
    /// Tries progressively shorter prefixes for nested-type imports.
    pub(super) fn resolve_module_file(
        &self,
        import_path: &[String],
        root_dir: &std::path::Path,
    ) -> Option<PathBuf> {
        let mut search_dirs = vec![root_dir.to_path_buf(), root_dir.join("lib")];
        let mut ancestor = root_dir.parent();
        while let Some(dir) = ancestor {
            let candidate = dir.join("lib");
            if candidate.is_dir() && !search_dirs.contains(&candidate) {
                search_dirs.push(candidate);
            }
            ancestor = dir.parent();
        }
        let min_segments = 1;
        let mut start = import_path.len();
        while start >= min_segments {
            let prefix = &import_path[..start];
            let mut relative = PathBuf::new();
            for seg in &prefix[..prefix.len().saturating_sub(1)] {
                relative.push(seg);
            }
            if let Some(last) = prefix.last() {
                relative.push(format!("{}.tr", last));
            }
            for dir in &search_dirs {
                let candidate = dir.join(&relative);
                if candidate.exists() {
                    return Some(candidate);
                }
            }
            start -= 1;
        }
        None
    }

    /// Load every transitively imported module's declarations so classes,
    /// enums, interfaces, and functions from sibling modules (e.g.
    /// `import forcefield;` -> `forcefield.tr`) are available during codegen.
    /// Declarations plus the parallel module tables produced by
    /// [`Self::load_module_declarations`].
    fn load_module_declarations(
        &mut self,
        program: &Program,
        root_dir: &std::path::Path,
    ) -> Result<LoadedDeclarations, String> {
        let mut all = program.declarations.clone();
        // Parallel to `all`: the module file stem each declaration came from.
        // Program declarations use a sentinel that cannot match a real module.
        let mut modules = vec!["\0program".to_string(); all.len()];
        // Parallel to `all`: a unique module identity (the import path) used to
        // disambiguate same-named classes from different modules.
        let mut module_ids = vec!["\0program".to_string(); all.len()];
        // Direct imports of each module, by module identity.
        let mut module_imports: HashMap<String, Vec<String>> = HashMap::new();
        let normalize_imports = |imports: &[crate::ast::Import]| -> Vec<String> {
            imports
                .iter()
                .map(|i| {
                    let mut path = i.path.clone();
                    if i.glob && path.last().is_some_and(|s| s == "*") {
                        path.pop();
                    }
                    path.join("::")
                })
                .collect()
        };
        module_imports.insert("\0program".to_string(), normalize_imports(&program.imports));
        let mut loaded: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
        let mut queue: Vec<Vec<String>> = program
            .imports
            .iter()
            .map(|i| {
                let mut path = i.path.clone();
                if i.glob && path.last().is_some_and(|s| s == "*") {
                    path.pop();
                }
                path
            })
            .collect();
        while let Some(import_path) = queue.pop() {
            let file = self
                .resolve_module_file(&import_path, root_dir)
                .ok_or_else(|| {
                    format!(
                        "codegen: cannot resolve module '{}'",
                        import_path.join(".")
                    )
                })?;
            if !loaded.insert(file.clone()) {
                continue;
            }
            let module = file
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            let source = std::fs::read_to_string(&file)
                .map_err(|e| format!("codegen: cannot read module '{}': {}", file.display(), e))?;
            let tokens = crate::lexer::tokenize(&source)
                .map_err(|e| format!("codegen: lexer error in module '{}': {}", file.display(), e))?;
            let ast = crate::parser::parse(tokens)
                .map_err(|e| format!("codegen: parser error in module '{}': {}", file.display(), e))?;
            // The semantic analyzer does not resolve imported symbols, so fall
            // back to the raw AST when it rejects a module.
            let mod_ast = match crate::analyzer::analyze(&ast) {
                Ok(a) => a,
                Err(_) => ast,
            };
            modules.extend(std::iter::repeat_n(module, mod_ast.declarations.len()));
            module_ids.extend(std::iter::repeat_n(
                import_path.join("::"),
                mod_ast.declarations.len(),
            ));
            module_imports.insert(import_path.join("::"), normalize_imports(&mod_ast.imports));
            all.extend(mod_ast.declarations);
            for inner in &mod_ast.imports {
                let mut path = inner.path.clone();
                if inner.glob && path.last().is_some_and(|s| s == "*") {
                    path.pop();
                }
                if !queue.contains(&path) {
                    queue.push(path);
                }
            }
        }
        rewrite_duplicate_class_names(&mut all, &module_ids, &module_imports);
        Ok((all, modules, module_ids, module_imports))
    }

    /// Create LLVM globals for module-level var/const declarations. Their
    /// initializer expressions are retained and emitted at the start of main.
    ///
    /// Globals are namespaced per module: the VM mangles module globals as
    /// `<module>.<name>`, so two modules may each declare `_cache` (Linecache
    /// and DataFile do). The first declaration keeps the bare name; later ones
    /// get a module-qualified key recorded in `global_scopes`, and identifier
    /// lookups resolve through `global_key`.
    fn register_globals(
        &mut self,
        declarations: &[Declaration],
        module_ids: &[String],
    ) -> Result<(), String> {
        for (i, decl) in declarations.iter().enumerate() {
            let (name, typ, init) = match decl {
                Declaration::VarDecl(d) | Declaration::ConstDecl(d) => {
                    (&d.name, d.typ.clone(), d.init.clone())
                }
                _ => continue,
            };
            let module = module_ids.get(i).cloned().unwrap_or_default();
            // A module redeclaring its own global keeps the first binding.
            if self
                .global_scopes
                .get(&module)
                .is_some_and(|scope| scope.contains_key(name))
            {
                continue;
            }
            let key = if !self.globals.contains_key(name) {
                name.clone()
            } else {
                let qualifier: String = module
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                let mut key = format!("{}__{}", qualifier, name);
                while self.globals.contains_key(&key) {
                    key.push('_');
                }
                key
            };
            let titrate_ty = typ.clone().unwrap_or_else(|| Type::simple("unknown"));
            let ty = match &typ {
                Some(t) => llvm_types::llvm_type(self.context, t)?,
                None => self.context.i32_type().into(),
            };
            let global = self.module.add_global(ty, None, &key);
            global.set_initializer(&ty.const_zero());
            self.globals.insert(key.clone(), super::GlobalVar {
                ptr: global.as_pointer_value(),
                ty,
                titrate_ty,
                init,
            });
            self.global_scopes
                .entry(module)
                .or_default()
                .insert(name.clone(), key.clone());
            self.global_order.push(key);
        }
        Ok(())
    }

    /// Resolve a bare global name in the current module's scope, falling back
    /// to its direct imports (sorted for determinism) and then the flat table.
    pub(super) fn global_key(&self, name: &str) -> Option<String> {
        if let Some(current) = self.current_module.as_ref() {
            if let Some(key) = self
                .global_scopes
                .get(current)
                .and_then(|scope| scope.get(name))
            {
                return Some(key.clone());
            }
            if let Some(imports) = self.module_imports.get(current) {
                let mut imports = imports.clone();
                imports.sort();
                imports.dedup();
                for module in imports {
                    if let Some(key) = self
                        .global_scopes
                        .get(&module)
                        .and_then(|scope| scope.get(name))
                    {
                        return Some(key.clone());
                    }
                }
            }
        }
        self.globals.contains_key(name).then(|| name.to_string())
    }

    /// Emit global initializer expressions at the start of main, in
    /// declaration order.
    fn init_globals(&mut self) -> Result<(), String> {
        let inits: Vec<(String, crate::ast::Expr, BasicTypeEnum<'ctx>)> = self
            .global_order
            .iter()
            .filter_map(|name| {
                self.globals
                    .get(name)
                    .and_then(|g| g.init.clone().map(|e| (name.clone(), e, g.ty)))
            })
            .collect();
        for (name, init, ty) in inits {
            let value = self.compile_expr(&init)?;
            let value = if value.get_type() != ty {
                self.cast_value_to_type(value, ty)?
            } else {
                value
            };
            let ptr = self.globals[&name].ptr;
            self.builder
                .build_store(ptr, value)
                .map_err(|e| format!("build_store global '{}' failed: {:?}", name, e))?;
        }
        Ok(())
    }

    /// Build the interface vtables for one class. Shared by the top-level
    /// class pass and by monomorphized generic classes, which are compiled on
    /// demand and therefore never reach the top-level pass.
    ///
    /// `iface_decls` supplies the real interface declarations (with default
    /// bodies) used to clone defaults into this class.
    pub(crate) fn build_interface_vtables_for_class(
        &mut self,
        class_decl: &ClassDecl,
        iface_decls: &[InterfaceDecl],
    ) -> Result<(), String> {
        let class_name = class_decl.name.clone();
        let iface_args = class_iface_type_args(class_decl, iface_decls);
        for iface_type in &class_decl.ifaces {
            let iface_name = iface_type.name();
            let Some(iface_info) = self.interface_infos.get(iface_name).cloned() else {
                continue;
            };
            let key = (iface_name.to_string(), class_name.clone());
            let mut class_methods = HashMap::new();
            for member in &class_decl.members {
                match member {
                    ClassMember::Method(m) | ClassMember::Constructor(m) => {
                        let fn_name = format!("{}_{}", class_name, m.name);
                        if let Some(fn_val) = self.module.get_function(&fn_name) {
                            class_methods.insert(m.name.clone(), fn_val);
                        }
                    }
                    _ => {}
                }
            }
            // Register a provisional table before compiling clones: a `this`
            // call inside a clone body must dispatch through this class's real
            // vtable, not the shared default's null placeholder. The final
            // table below replaces this global in place.
            if let Some(vt) = create_interface_vtable(
                self.context,
                &self.module,
                &class_name,
                iface_name,
                &iface_info.method_names,
                &class_methods,
                &iface_info.default_methods,
            ) {
                self.interface_vtables.insert(key.clone(), vt);
            }
            // Fill interface defaults the class does not override with
            // per-class clones so `this` calls inside default bodies resolve
            // to this class.
            if let Some(idecl) = iface_decls.iter().find(|d| d.name == iface_name) {
                for sig in &idecl.methods {
                    let Some(body) = sig.body.as_ref() else {
                        continue;
                    };
                    if class_methods.contains_key(&sig.name) {
                        continue;
                    }
                    let args = iface_args.get(iface_name).cloned().unwrap_or_default();
                    let specialized = iface_method_sig_for_class(idecl, &args, sig);
                    // See finalize_interface_vtables_for_class: interface-
                    // returning defaults recurse into the same iterator
                    // family, so their erased shared body is kept.
                    if specialized
                        .return_type
                        .as_ref()
                        .is_some_and(|t| self.is_interface_ty(t))
                    {
                        continue;
                    }
                    let body = specialized.body.as_deref().unwrap_or(body);
                    let clone_fn = self.ensure_default_clone(&class_name, &specialized, body)?;
                    class_methods.insert(sig.name.clone(), clone_fn);
                }
            }
            if let Some(vt) = create_interface_vtable(
                self.context,
                &self.module,
                &class_name,
                iface_name,
                &iface_info.method_names,
                &class_methods,
                &iface_info.default_methods,
            ) {
                self.interface_vtables.insert(key, vt);
            }
        }
        Ok(())
    }

    pub fn compile_program(
        &mut self,
        program: &Program,
        object_path: &Path,
        release: bool,
        root_dir: &std::path::Path,
    ) -> Result<(), String> {
        // Record the release flag so that compile_function / compile_for can
        // emit the appropriate optimization hints.
        self.release_mode = release;
        self.declare_natives();

        // Merge declarations from imported modules so classes from sibling
        // files (e.g. `import forcefield;` -> forcefield.tr) are compiled.
        let (all_declarations, decl_modules, decl_module_ids, module_imports) =
            self.load_module_declarations(program, root_dir)?;
        self.module_imports = module_imports;

        self.register_globals(&all_declarations, &decl_module_ids)?;

        // Register all function declarations first (for recursion and
        // forward references from class methods). Generic functions are
        // stashed separately for on-demand monomorphization.
        for decl in &all_declarations {
            if let Declaration::Function(f) = decl {
                if f.type_params.is_empty() {
                    self.fn_decl_overloads.insert((f.name.clone(), f.params.len()), f.clone());
                    self.fn_decl_typed.insert(
                        (
                            f.name.clone(),
                            Self::fn_type_key(
                                &f.params.iter().map(|p| p.typ.clone()).collect::<Vec<_>>(),
                            ),
                        ),
                        f.clone(),
                    );
                    self.function_decls.insert(f.name.clone(), f.clone());
                } else {
                    self.register_generic_decl(f);
                }
            }
        }

        // First pass: compile all enum declarations.
        for decl in &all_declarations {
            if let Declaration::Enum(enum_decl) = decl {
                let enum_info = compile_enum_decl(self.context, &self.module, enum_decl)?;
                self.enum_infos.insert(enum_decl.name.clone(), enum_info);
            }
        }

        // Pass: compile all interface declarations.
        for decl in &all_declarations {
            if let Declaration::Interface(iface_decl) = decl {
                self.compile_interface_decl(iface_decl)?;
            }
        }

        // Pre-declare every function before class bodies compile: a module-
        // qualified call inside a constructor (e.g. `DataFile.load`) must bind
        // to its own module's symbol, not a same-named overload in another
        // module that happened to register its bare name first.
        for (decl, module) in all_declarations.iter().zip(decl_modules.iter()) {
            if let Declaration::Function(f) = decl {
                if f.name != "main" && f.type_params.is_empty() {
                    let fn_val = self.declare_user_function(f)?;
                    let key = (
                        module.clone(),
                        f.name.clone(),
                        Self::fn_type_key(
                            &f.params.iter().map(|p| p.typ.clone()).collect::<Vec<_>>(),
                        ),
                    );
                    self.module_fn_typed.insert(key, fn_val);
                }
            }
        }

        // Record each class method's return type so `infer_expr_type` can
        // resolve `obj.method()` calls on user classes (a double-returning
        // method must not be treated as int).
        for decl in &all_declarations {
            if let Declaration::Class(class_decl) = decl {
                self.class_decls
                    .insert(class_decl.name.clone(), class_decl.clone());
                let mut methods = HashMap::new();
                for member in &class_decl.members {
                    match member {
                        ClassMember::Method(m) | ClassMember::Constructor(m) => {
                            let ret = m
                                .return_type
                                .clone()
                                .unwrap_or_else(|| Type::simple("void"));
                            methods.insert(m.name.clone(), ret);
                        }
                        _ => {}
                    }
                }
                self.class_method_returns
                    .insert(class_decl.name.clone(), methods);
            }
        }

        // Register all class skeletons first: a method of class A may contain
        // `new B(...)` even when B is declared after A.
        for decl in &all_declarations {
            if let Declaration::Class(class_decl) = decl {
                if class_decl.type_params.is_empty() {
                    self.register_class_skeleton(class_decl)?;
                }
            }
        }

        // Publish all method overload symbols before any body compiles, so a
        // call to a method declared later binds to its own arity.
        for decl in &all_declarations {
            if let Declaration::Class(class_decl) = decl {
                if class_decl.type_params.is_empty() {
                    self.predeclare_class_method_overloads(class_decl)?;
                }
            }
        }

        // Second pass: compile all class declarations (build struct types, vtables, methods).
        // Generic classes compile on demand via monomorphization instead.
        for (decl, module) in all_declarations.iter().zip(decl_module_ids.iter()) {
            if let Declaration::Class(class_decl) = decl {
                if class_decl.type_params.is_empty() {
                    self.current_module = Some(module.clone());
                    self.compile_class_decl(class_decl)?;
                    self.compile_remaining_constructors(class_decl)?;
                }
            }
        }

        // Third pass: build interface vtables for classes that implement interfaces.
        // Generic classes are skipped here as well; their vtables are built
        // when they are instantiated (see `build_interface_vtables_for_class`).
        let iface_decls: Vec<InterfaceDecl> = all_declarations
            .iter()
            .filter_map(|d| match d {
                Declaration::Interface(idecl) => Some(idecl.clone()),
                _ => None,
            })
            .collect();
        for decl in &all_declarations {
            if let Declaration::Class(class_decl) = decl {
                if class_decl.type_params.is_empty() {
                    self.build_interface_vtables_for_class(class_decl, &iface_decls)?;
                }
            }
        }

        // Compile all non-generic, non-main functions first.
        for (decl, module) in all_declarations.iter().zip(decl_module_ids.iter()) {
            if let Declaration::Function(f) = decl {
                if f.name != "main" && f.type_params.is_empty() {
                    self.current_module = Some(module.clone());
                    self.compile_function(f)?;
                }
            }
        }

        // Find and compile main.
        let main_decl = program
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Function(f) if f.name == "main" => Some(f),
                _ => None,
            })
            .ok_or("codegen: no `main` function found")?;

        // `main` is a program declaration, so bare calls inside it resolve
        // against the program's own imports.
        self.current_module = Some("\0program".to_string());
        self.compile_main(main_decl)?;

        // Verify the module.
        if let Err(err) = self.module.verify() {
            return Err(format!(
                "LLVM module verification failed:\n{}",
                err.to_string()
            ));
        }

        // Emit the object file.
        self.write_object(object_path, release)?;

        Ok(())
    }
    /// Compile a typed program to LLVM IR text (without writing an object file).
    ///
    /// This runs the same codegen pipeline as [`compile_program`] but skips
    /// the target-machine / object-file step, returning the IR as a string
    /// instead. Useful for testing and debugging.
    pub fn compile_program_to_ir_text(
        &mut self,
        program: &Program,
        root_dir: &std::path::Path,
    ) -> Result<String, String> {
        self.declare_natives();

        let (all_declarations, decl_modules, decl_module_ids, module_imports) =
            self.load_module_declarations(program, root_dir)?;
        self.module_imports = module_imports;

        self.register_globals(&all_declarations, &decl_module_ids)?;

        // Register all function declarations first (for recursion and
        // forward references from class methods). Generic functions are
        // stashed separately for on-demand monomorphization.
        for decl in &all_declarations {
            if let Declaration::Function(f) = decl {
                if f.type_params.is_empty() {
                    self.fn_decl_overloads.insert((f.name.clone(), f.params.len()), f.clone());
                    self.fn_decl_typed.insert(
                        (
                            f.name.clone(),
                            Self::fn_type_key(
                                &f.params.iter().map(|p| p.typ.clone()).collect::<Vec<_>>(),
                            ),
                        ),
                        f.clone(),
                    );
                    self.function_decls.insert(f.name.clone(), f.clone());
                } else {
                    self.register_generic_decl(f);
                }
            }
        }

        // First pass: compile all enum declarations.
        for decl in &all_declarations {
            if let Declaration::Enum(enum_decl) = decl {
                let enum_info = compile_enum_decl(self.context, &self.module, enum_decl)?;
                self.enum_infos.insert(enum_decl.name.clone(), enum_info);
            }
        }

        // Pass: compile all interface declarations.
        for decl in &all_declarations {
            if let Declaration::Interface(iface_decl) = decl {
                self.compile_interface_decl(iface_decl)?;
            }
        }

        // Pre-declare functions before class bodies compile so module-qualified
        // calls inside constructors bind to their own module's symbol.
        for (decl, module) in all_declarations.iter().zip(decl_modules.iter()) {
            if let Declaration::Function(f) = decl {
                if f.name != "main" && f.type_params.is_empty() {
                    let fn_val = self.declare_user_function(f)?;
                    let key = (
                        module.clone(),
                        f.name.clone(),
                        Self::fn_type_key(
                            &f.params.iter().map(|p| p.typ.clone()).collect::<Vec<_>>(),
                        ),
                    );
                    self.module_fn_typed.insert(key, fn_val);
                }
            }
        }

        // Record each class declaration and method return type before
        // compiling any class, so a derived class can resolve its parent's
        // methods/fields when building its vtable regardless of order.
        for decl in &all_declarations {
            if let Declaration::Class(class_decl) = decl {
                self.class_decls
                    .insert(class_decl.name.clone(), class_decl.clone());
                let mut methods = HashMap::new();
                for member in &class_decl.members {
                    match member {
                        ClassMember::Method(m) | ClassMember::Constructor(m) => {
                            let ret = m
                                .return_type
                                .clone()
                                .unwrap_or_else(|| Type::simple("void"));
                            methods.insert(m.name.clone(), ret);
                        }
                        _ => {}
                    }
                }
                self.class_method_returns
                    .insert(class_decl.name.clone(), methods);
            }
        }

        // Register skeletons before compiling any method bodies.
        for decl in &all_declarations {
            if let Declaration::Class(class_decl) = decl {
                if class_decl.type_params.is_empty() {
                    self.register_class_skeleton(class_decl)?;
                }
            }
        }

        // Publish all method overload symbols before any body compiles, so a
        // call to a method declared later binds to its own arity.
        for decl in &all_declarations {
            if let Declaration::Class(class_decl) = decl {
                if class_decl.type_params.is_empty() {
                    self.predeclare_class_method_overloads(class_decl)?;
                }
            }
        }

        // Second pass: compile all class declarations. Generic classes
        // compile on demand via monomorphization instead.
        for (decl, module) in all_declarations.iter().zip(decl_module_ids.iter()) {
            if let Declaration::Class(class_decl) = decl {
                if class_decl.type_params.is_empty() {
                    self.current_module = Some(module.clone());
                    self.compile_class_decl(class_decl)?;
                    self.compile_remaining_constructors(class_decl)?;
                }
            }
        }

        // Compile all non-generic, non-main functions first.
        for (decl, module) in all_declarations.iter().zip(decl_module_ids.iter()) {
            if let Declaration::Function(f) = decl {
                if f.name != "main" && f.type_params.is_empty() {
                    self.current_module = Some(module.clone());
                    self.compile_function(f)?;
                }
            }
        }

        // Find and compile main.
        let main_idx = all_declarations
            .iter()
            .position(|d| matches!(d, Declaration::Function(f) if f.name == "main"))
            .ok_or("codegen: no `main` function found")?;
        let main_decl = match &all_declarations[main_idx] {
            Declaration::Function(f) => f,
            _ => unreachable!("position matched a function declaration"),
        };

        self.current_module = decl_module_ids.get(main_idx).cloned();
        self.compile_main(main_decl)?;

        // Verify the module.
        if let Err(err) = self.module.verify() {
            return Err(format!(
                "LLVM module verification failed:\n{}",
                err.to_string()
            ));
        }

        Ok(self.module.print_to_string().to_string())
    }

    /// Emit a call to the `llvm.memset.p0.i64` intrinsic to zero-initialize
    /// `size` bytes starting at `ptr`. This is used to zero out freshly
    /// allocated class instances and arrays instead of emitting
    /// element-by-element stores.
    ///
    /// The intrinsic is declared (lazily) as:
    ///   `void @llvm.memset.p0.i64(i8* dest, i8 val, i64 len, i1 is_volatile)`
    pub fn emit_memset_zero(
        &self,
        ptr: PointerValue<'ctx>,
        size: IntValue<'ctx>,
    ) -> Result<(), String> {
        let i8_ty = self.context.i8_type();
        let i64_ty = self.context.i64_type();
        let i1_ty = self.context.bool_type();
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let void_ty = self.context.void_type();

        let fn_ty = void_ty.fn_type(
            &[i8_ptr.into(), i8_ty.into(), i64_ty.into(), i1_ty.into()],
            false,
        );

        // Declare the intrinsic if it isn't already in the module.
        let memset_fn = match self.module.get_function("llvm.memset.p0.i64") {
            Some(f) => f,
            None => self.module.add_function("llvm.memset.p0.i64", fn_ty, None),
        };

        let zero_val = i8_ty.const_int(0, false);
        let is_volatile = i1_ty.const_int(0, false);
        self.builder
            .build_call(
                memset_fn,
                &[ptr.into(), zero_val.into(), size.into(), is_volatile.into()],
                "memset.zero",
            )
            .map_err(|e| format!("build_call memset failed: {:?}", e))?;
        Ok(())
    }

    /// Attach `!llvm.loop` metadata with vectorization hints to the terminator
    /// of `loop_block` (typically the latch/cond branch of a for/while loop).
    ///
    /// The emitted metadata looks like:
    ///   `!llvm.loop !N` where `!N = !{!N, !{!"llvm.loop.vectorize.enable", i32 1}}`
    ///
    /// This is a hint only; LLVM may still choose not to vectorize.
    pub fn add_vectorize_metadata(
        &self,
        loop_block: inkwell::basic_block::BasicBlock<'ctx>,
    ) -> Result<(), String> {
        let i32_ty = self.context.i32_type();
        let enable_str = self.context.metadata_string("llvm.loop.vectorize.enable");
        let enable_val = i32_ty.const_int(1, false);
        let enable_node = self
            .context
            .metadata_node(&[enable_str.into(), enable_val.into()]);
        let width_str = self.context.metadata_string("llvm.loop.vectorize.width");
        let width_val = i32_ty.const_int(4, false);
        let width_node = self
            .context
            .metadata_node(&[width_str.into(), width_val.into()]);
        let loop_node = self
            .context
            .metadata_node(&[enable_node.into(), width_node.into()]);
        let terminator = loop_block.get_terminator().ok_or_else(|| {
            "codegen: loop block has no terminator for vectorize metadata".to_string()
        })?;
        terminator
            .set_metadata(loop_node, self.context.get_kind_id("llvm.loop"))
            .map_err(|e| format!("set_metadata llvm.loop failed: {:?}", e))?;
        Ok(())
    }

    /// Apply release-mode optimization attributes to a freshly-created
    /// function value:
    ///   - `alwaysinline` on small functions (< 10 statements)
    ///
    /// The fast calling convention is deliberately NOT applied here: a
    /// `fastcc` + `alwaysinline` function whose return value flows through
    /// the native-call marshalling alloca makes LLVM's optimizer mis-compile
    /// the marshal into `store to poison` (undefined behavior), so the
    /// `--release` binary crashes. Keeping internal functions on the default
    /// convention and relying on `alwaysinline` avoids the bad codegen while
    /// retaining the inlining benefit.
    ///
    /// `statement_count` is the number of top-level statements in the
    /// function body. The caller is responsible for passing an accurate count.
    pub fn apply_release_attrs(
        &self,
        fn_val: FunctionValue<'ctx>,
        statement_count: usize,
        is_external: bool,
    ) {
        if !self.release_mode {
            return;
        }

        // Small internal functions get alwaysinline.
        if !is_external && statement_count < 10 {
            // alwaysinline is an enum attribute. We look it up by name to be
            // robust across LLVM versions.
            let kind_id = Attribute::get_named_enum_kind_id("alwaysinline");
            let attr = self.context.create_enum_attribute(kind_id, 0);
            fn_val.add_attribute(AttributeLoc::Function, attr);
        }
    }

    /// Write the module to an object file using the native target.
    pub(super) fn write_object(&self, path: &Path, release: bool) -> Result<(), String> {
        // Initialize the X86 target directly via the individual
        // LLVMInitializeX86* functions. This avoids relying on the
        // #[no_mangle] LLVM_InitializeNativeTarget symbol (called by
        // inkwell's Target::initialize_native), which may not resolve
        // correctly when the inkwell feature version and the installed
        // LLVM version differ. The X86 target is always available because
        // the `target-x86` inkwell feature is enabled.
        target_wrappers::initialize_x86();

        let triple = TargetMachine::get_default_triple();
        let target =
            Target::from_triple(&triple).map_err(|e| format!("failed to get target: {}", e))?;

        // The target machine's own pipeline only emits code; for release builds
        // the module is optimized explicitly via `run_passes` below, so pass
        // `OptimizationLevel::None` here to avoid running the pipeline twice.
        let opt_level = OptimizationLevel::None;

        let target_machine = target
            .create_target_machine(
                &triple,
                TargetMachine::get_host_cpu_name()
                    .to_str()
                    .unwrap_or("generic"),
                TargetMachine::get_host_cpu_features()
                    .to_str()
                    .unwrap_or(""),
                opt_level,
                // Emit position-independent code: Linux toolchains default to
                // PIE executables and reject absolute relocations in objects.
                RelocMode::PIC,
                CodeModel::Default,
            )
            .ok_or("failed to create target machine")?;

        // For release builds, run the LLVM optimization pipeline explicitly.
        // `write_to_file` only emits the object; without this, the generated
        // code is unoptimized and --release is no faster than a debug build.
        if release {
            // The module has no data layout of its own; LLVM's optimization
            // passes are target-sensitive, so adopt the target machine's data
            // layout and triple before optimizing. Without this, `default<O3>`
            // can emit code that crashes at runtime.
            let data_layout = target_machine.get_target_data().get_data_layout();
            self.module.set_data_layout(&data_layout);
            self.module.set_triple(&triple);

            let options = inkwell::passes::PassBuilderOptions::create();
            self.module
                .run_passes("default<O2>", &target_machine, options)
                .map_err(|e| format!("LLVM optimization failed: {}", e))?;
        }

        target_machine
            .write_to_file(&self.module, FileType::Object, path)
            .map_err(|e| format!("failed to write object file: {}", e))?;

        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Duplicate class-name disambiguation
// ---------------------------------------------------------------------------

/// Give every duplicate class declaration after the first a unique alias and
/// rewrite references to the alias each declaration's own module resolves to.
///
/// `class_infos`, `class_decls` and `classes_compiled` are keyed by bare class
/// name, so a second class with the same name is silently dropped: its methods
/// are predeclared but never compiled, leaving unresolved externals. Aliasing
/// keeps every declaration compiled under a distinct symbol while each module
/// still binds to the class it actually imports.
fn rewrite_duplicate_class_names(
    all: &mut [Declaration],
    module_ids: &[String],
    module_imports: &HashMap<String, Vec<String>>,
) {
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, decl) in all.iter().enumerate() {
        if let Declaration::Class(c) = decl {
            by_name.entry(c.name.clone()).or_default().push(i);
        }
    }
    // alias_of[i] is declaration i's final class name; absent means unchanged.
    let mut alias_of: HashMap<usize, String> = HashMap::new();
    let mut used: std::collections::HashSet<String> = all
        .iter()
        .filter_map(|d| match d {
            Declaration::Class(c) => Some(c.name.clone()),
            _ => None,
        })
        .collect();
    for (name, indices) in by_name.iter().filter(|(_, v)| v.len() > 1) {
        for (n, &i) in indices.iter().enumerate().skip(1) {
            let mut alias = format!("{}__du{}", name, n + 1);
            while !used.insert(alias.clone()) {
                alias.push('_');
            }
            alias_of.insert(i, alias);
        }
    }
    if alias_of.is_empty() {
        return;
    }
    // Constructor parameter counts per class declaration, used to pick the
    // right duplicate for `new Name(args)`.
    let ctor_arities: HashMap<usize, Vec<usize>> = all
        .iter()
        .enumerate()
        .filter_map(|(i, d)| match d {
            Declaration::Class(c) => {
                let arities: Vec<usize> = c
                    .members
                    .iter()
                    .filter_map(|m| match m {
                        ClassMember::Constructor(ctor) => Some(
                            ctor.params.iter().filter(|p| p.name != "self").count(),
                        ),
                        _ => None,
                    })
                    .collect();
                if arities.is_empty() {
                    None
                } else {
                    Some((i, arities))
                }
            }
            _ => None,
        })
        .collect();
    for (i, decl) in all.iter_mut().enumerate() {
        let module = module_ids.get(i).map(String::as_str).unwrap_or("");
        let imports = module_imports.get(module);
        let mut rename: HashMap<String, String> = HashMap::new();
        for (name, indices) in by_name.iter().filter(|(_, v)| v.len() > 1) {
            // A class always resolves its own name to itself; anything else in
            // the module takes that module's imported/primary declaration.
            let chosen = if indices.contains(&i) {
                i
            } else {
                resolve_duplicate_class(indices, module, imports, module_ids)
            };
            let target = alias_of.get(&chosen).cloned().unwrap_or_else(|| name.clone());
            if target != *name {
                rename.insert(name.clone(), target);
            }
        }
        // Constructor-arity disambiguation only among this module's own
        // declarations: a class imported from elsewhere keeps normal module
        // resolution (applying arity globally once mis-bound an imported
        // HashMap and regressed test_copy).
        let mut arity_alias: HashMap<usize, Option<String>> = HashMap::new();
        for (name, indices) in by_name.iter().filter(|(_, v)| v.len() > 1) {
            let own: Vec<usize> = indices
                .iter()
                .copied()
                .filter(|idx| module_ids.get(*idx).map(String::as_str) == Some(module))
                .collect();
            if own.len() < 2 {
                continue;
            }
            for idx in own {
                if let Some(arities) = ctor_arities.get(&idx) {
                    for &arity in arities {
                        let alias = alias_of
                            .get(&idx)
                            .cloned()
                            .unwrap_or_else(|| name.clone());
                        match arity_alias.get_mut(&arity) {
                            // Two classes with the same ctor arity: no choice.
                            Some(slot) => *slot = None,
                            None => {
                                arity_alias.insert(arity, Some(alias));
                            }
                        }
                    }
                }
            }
            for (arity, alias) in arity_alias.drain() {
                if let Some(alias) = alias {
                    rename.insert(format!("{}#{}", name, arity), alias);
                }
            }
        }
        if !rename.is_empty() {
            rewrite_declaration(decl, &rename);
        }
    }
}

/// Pick the declaration a bare class reference in `module` means: the module's
/// own class first, then a directly imported one, then the sole candidate, and
/// finally the first declaration. First-wins matches the VM's runtime class
/// lookup (it scans the class list and stops at the first name match).
fn resolve_duplicate_class(
    indices: &[usize],
    module: &str,
    imports: Option<&Vec<String>>,
    module_ids: &[String],
) -> usize {
    if let Some(own) = indices
        .iter()
        .find(|&&i| module_ids.get(i).map(String::as_str) == Some(module))
    {
        return *own;
    }
    if let Some(imps) = imports {
        if let Some(imported) = indices
            .iter()
            .find(|&&i| imps.iter().any(|imp| module_ids.get(i) == Some(imp)))
        {
            return *imported;
        }
    }
    if indices.len() == 1 {
        return indices[0];
    }
    indices[0]
}

fn rewrite_declaration(decl: &mut Declaration, map: &HashMap<String, String>) {
    match decl {
        Declaration::Function(f) => {
            for p in &mut f.params {
                rewrite_type(&mut p.typ, map);
            }
            if let Some(r) = &mut f.return_type {
                rewrite_type(r, map);
            }
            rewrite_block(&mut f.body, map);
        }
        Declaration::Class(c) => {
            if let Some(alias) = map.get(&c.name).cloned() {
                let old = std::mem::replace(&mut c.name, alias.clone());
                for member in &mut c.members {
                    if let ClassMember::Constructor(m) | ClassMember::Method(m) = member {
                        if m.name == old {
                            m.name = alias.clone();
                        }
                    }
                }
            }
            if let Some(parent) = &mut c.parent {
                rewrite_type(parent, map);
            }
            for iface in &mut c.ifaces {
                rewrite_type(iface, map);
            }
            for member in &mut c.members {
                match member {
                    ClassMember::Field(f) => {
                        rewrite_type(&mut f.typ, map);
                        if let Some(init) = &mut f.init {
                            rewrite_expr(init, map);
                        }
                    }
                    ClassMember::Method(m) | ClassMember::Constructor(m) => {
                        for p in &mut m.params {
                            rewrite_type(&mut p.typ, map);
                        }
                        if let Some(r) = &mut m.return_type {
                            rewrite_type(r, map);
                        }
                        rewrite_block(&mut m.body, map);
                    }
                }
            }
        }
        Declaration::Interface(i) => {
            for parent in &mut i.parents {
                rewrite_type(parent, map);
            }
            for m in &mut i.methods {
                for p in &mut m.params {
                    rewrite_type(&mut p.typ, map);
                }
                if let Some(r) = &mut m.return_type {
                    rewrite_type(r, map);
                }
                if let Some(body) = &mut m.body {
                    rewrite_block(body, map);
                }
            }
        }
        Declaration::Enum(e) => {
            for v in &mut e.variants {
                for f in &mut v.fields {
                    rewrite_type(&mut f.typ, map);
                }
            }
        }
        Declaration::VarDecl(v) | Declaration::ConstDecl(v) => {
            if let Some(t) = &mut v.typ {
                rewrite_type(t, map);
            }
            if let Some(init) = &mut v.init {
                rewrite_expr(init, map);
            }
        }
    }
}

fn rewrite_type(ty: &mut Type, map: &HashMap<String, String>) {
    match ty {
        Type::Named { name, params } => {
            if let Some(alias) = map.get(name) {
                *name = alias.clone();
            } else if let Some((prefix, last)) = split_qualified(name) {
                if let Some(alias) = map.get(last) {
                    *name = format!("{}{}", prefix, alias);
                }
            }
            for p in params {
                rewrite_type(p, map);
            }
        }
        Type::Ref(inner) | Type::MutRef(inner) => rewrite_type(inner, map),
        Type::Tuple(items) => {
            for item in items {
                rewrite_type(item, map);
            }
        }
    }
}

/// Split `Module.Class` / `Module::Class` into (prefix including separator, last).
fn split_qualified(name: &str) -> Option<(&str, &str)> {
    if let Some(pos) = name.rfind("::") {
        return Some((&name[..pos + 2], &name[pos + 2..]));
    }
    name.rfind('.').map(|pos| (&name[..pos + 1], &name[pos + 1..]))
}

fn rewrite_block(block: &mut [crate::ast::Stmt], map: &HashMap<String, String>) {
    for stmt in block {
        rewrite_stmt(stmt, map);
    }
}

fn rewrite_stmt(stmt: &mut crate::ast::Stmt, map: &HashMap<String, String>) {
    use crate::ast::Stmt;
    match stmt {
        Stmt::Block(b) => rewrite_block(b, map),
        Stmt::Expr(e) => rewrite_expr(e, map),
        Stmt::If(s) => {
            rewrite_expr(&mut s.condition, map);
            rewrite_block(&mut s.then_branch, map);
            if let Some(b) = &mut s.else_branch {
                rewrite_block(b, map);
            }
        }
        Stmt::While(s) => {
            rewrite_expr(&mut s.condition, map);
            rewrite_block(&mut s.body, map);
        }
        Stmt::DoWhile(s) => {
            rewrite_block(&mut s.body, map);
            rewrite_expr(&mut s.condition, map);
        }
        Stmt::WhileLet(s) => {
            rewrite_expr(&mut s.expr, map);
            rewrite_block(&mut s.body, map);
        }
        Stmt::For(s) => {
            rewrite_expr(&mut s.iterable, map);
            rewrite_block(&mut s.body, map);
        }
        Stmt::CFor(s) => {
            if let Some(init) = &mut s.init {
                rewrite_stmt(init, map);
            }
            if let Some(cond) = &mut s.condition {
                rewrite_expr(cond, map);
            }
            if let Some(inc) = &mut s.increment {
                rewrite_expr(inc, map);
            }
            rewrite_block(&mut s.body, map);
        }
        Stmt::Return(e) => {
            if let Some(e) = e {
                rewrite_expr(e, map);
            }
        }
        Stmt::Break | Stmt::Continue => {}
        Stmt::Switch(s) => {
            rewrite_expr(&mut s.expr, map);
            for case in &mut s.cases {
                rewrite_block(&mut case.body, map);
            }
            if let Some(b) = &mut s.default {
                rewrite_block(b, map);
            }
        }
        Stmt::With(s) => {
            rewrite_expr(&mut s.resource_expr, map);
            if let Some(t) = &mut s.var_type {
                rewrite_type(t, map);
            }
            rewrite_block(&mut s.body, map);
        }
        Stmt::VarDecl(v) | Stmt::ConstDecl(v) => {
            if let Some(t) = &mut v.typ {
                rewrite_type(t, map);
            }
            if let Some(init) = &mut v.init {
                rewrite_expr(init, map);
            }
        }
        Stmt::TupleDestructure { expr, .. } => rewrite_expr(expr, map),
        Stmt::Throw(e, _) => rewrite_expr(e, map),
        Stmt::TryCatch { try_block, catch_var_type, catch_block, .. } => {
            rewrite_block(try_block, map);
            if let Some(t) = catch_var_type {
                rewrite_type(t, map);
            }
            rewrite_block(catch_block, map);
        }
    }
}

fn rewrite_expr(expr: &mut crate::ast::Expr, map: &HashMap<String, String>) {
    use crate::ast::Expr;
    match expr {
        Expr::Literal(..) | Expr::Identifier(..) | Expr::This(_) | Expr::Super(_) | Expr::Unit(_) => {}
        Expr::Binary(a, _, b, _) => {
            rewrite_expr(a, map);
            rewrite_expr(b, map);
        }
        Expr::Unary(_, a, _) | Expr::OwnedDeref(a, _) | Expr::OwnedBox(_, a, _) | Expr::ErrorPropagation(a, _) | Expr::Await(a, _) => {
            rewrite_expr(a, map)
        }
        Expr::Call(f, args, type_args, _) => {
            rewrite_expr(f, map);
            for a in args {
                rewrite_expr(a, map);
            }
            for t in type_args {
                rewrite_type(t, map);
            }
        }
        Expr::MemberAccess(obj, _, _) => {
            if let Expr::Identifier(name, _) = &mut **obj {
                if let Some(alias) = map.get(name) {
                    *name = alias.clone();
                }
            }
            rewrite_expr(obj, map);
        }
        Expr::Index(a, b, _) => {
            rewrite_expr(a, map);
            rewrite_expr(b, map);
        }
        Expr::New(t, args, _) => {
            // Constructor-arity alias wins over the plain type rename.
            if let Type::Named { name, .. } = t {
                if let Some(alias) = map.get(&format!("{}#{}", name, args.len())) {
                    *name = alias.clone();
                }
            }
            rewrite_type(t, map);
            for a in args {
                rewrite_expr(a, map);
            }
        }
        Expr::RegionAlloc(t, a, _) => {
            rewrite_type(t, map);
            rewrite_expr(a, map);
        }
        Expr::RefExpr(a, _, _) => rewrite_expr(a, map),
        Expr::UnsafeBlock(b, _) | Expr::RegionBlock(b, _) => rewrite_block(b, map),
        Expr::Cast(a, t, _) | Expr::Is(a, t, _) => {
            rewrite_expr(a, map);
            rewrite_type(t, map);
        }
        Expr::StaticCall { class_name, args, .. } => {
            if let Some(alias) = map.get(class_name) {
                *class_name = alias.clone();
            }
            for a in args {
                rewrite_expr(a, map);
            }
        }
        Expr::Assign(a, b, _) => {
            rewrite_expr(a, map);
            rewrite_expr(b, map);
        }
        Expr::Ternary { condition, then_expr, else_expr, .. } => {
            rewrite_expr(condition, map);
            rewrite_expr(then_expr, map);
            rewrite_expr(else_expr, map);
        }
        Expr::Range(a, b, _) | Expr::RangeInclusive(a, b, _) => {
            rewrite_expr(a, map);
            rewrite_expr(b, map);
        }
        Expr::Tuple(items, _) => {
            for item in items {
                rewrite_expr(item, map);
            }
        }
        Expr::Closure { params, return_type, body, expr, .. } => {
            for (_, t) in params {
                rewrite_type(t, map);
            }
            rewrite_type(return_type, map);
            rewrite_block(body, map);
            if let Some(e) = expr {
                rewrite_expr(e, map);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Declaration;

    fn parse_functions(source: &str) -> Vec<FnDecl> {
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let program = crate::parser::parse(tokens).expect("parse");
        program
            .declarations
            .into_iter()
            .filter_map(|d| match d {
                Declaration::Function(f) => Some(f),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn duplicate_declarations_keep_first_symbol_for_bare_lookup() {
        let fns = parse_functions(
            "public fn foo(x: double): double { return x; } \
             public fn foo(x: double): double { return x + 1.0; } \
             public fn main(): void {}",
        );
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "test");
        let first = backend
            .declare_user_function(&fns[0])
            .expect("first declaration");
        let second = backend
            .declare_user_function(&fns[1])
            .expect("duplicate declaration");
        let first_name = first.get_name().to_str().expect("first name").to_string();
        let second_name = second.get_name().to_str().expect("second name").to_string();
        assert_ne!(
            first_name, second_name,
            "duplicate declaration must get its own __d2 symbol"
        );
        let resolved = backend
            .resolve_user_fn_typed("foo", &[Type::simple("double")])
            .expect("bare-name lookup");
        let resolved_name = resolved.get_name().to_str().expect("resolved name");
        assert_eq!(
            resolved_name,
            first_name.as_str(),
            "bare-name lookup must never select the duplicate wrapper"
        );
    }

    #[test]
    fn duplicate_generic_registration_is_diagnosed() {
        let fns = parse_functions(
            "public fn foo<T>(x: T): T { return x; }
             public fn foo<T>(x: T): T { return x; }
             public fn main(): void {}",
        );
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "test");
        backend.register_generic_decl(&fns[0]);
        assert!(
            backend.overload_warnings.is_empty(),
            "the first generic registration is unambiguous"
        );
        backend.register_generic_decl(&fns[1]);
        let warning = backend
            .overload_warnings
            .iter()
            .find(|w| w.contains("ambiguous generic overload 'foo'"))
            .expect("two distinct generic declarations with the same name/arity must be diagnosed");
        assert!(
            warning.contains(&fns[0].span.to_string())
                && warning.contains(&fns[1].span.to_string()),
            "the diagnostic must name both declarations, got: {}",
            warning
        );
    }

    #[test]
    fn duplicate_typed_registration_is_diagnosed() {
        let fns = parse_functions(
            "public fn foo(x: double): double { return x; }
             public fn foo(x: double): double { return x + 1.0; }
             public fn main(): void {}",
        );
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "test");
        let first = backend
            .declare_user_function(&fns[0])
            .expect("first declaration");
        assert!(
            backend.overload_warnings.is_empty(),
            "the first registration is unambiguous"
        );
        let second = backend
            .declare_user_function(&fns[1])
            .expect("duplicate declaration");
        assert_ne!(
            first.get_name(),
            second.get_name(),
            "the duplicate still gets its own symbol"
        );
        let warning = backend
            .overload_warnings
            .iter()
            .find(|w| w.contains("ambiguous overload 'foo'"))
            .expect("two distinct declarations with the same typed key must be diagnosed");
        assert!(
            warning.contains(&fns[0].span.to_string())
                && warning.contains(&fns[1].span.to_string()),
            "the diagnostic must name both declarations, got: {}",
            warning
        );
        let resolved = backend
            .resolve_user_fn_typed("foo", &[Type::simple("double")])
            .expect("bare-name lookup");
        assert_eq!(
            resolved.get_name(),
            first.get_name(),
            "the warning must not change first-wins resolution"
        );
    }

    #[test]
    fn recompiling_a_declaration_does_not_add_another_entry_block() {
        let fns = parse_functions(
            "public fn foo(x: double): double { return x; } \
             public fn main(): void {}",
        );
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "test");
        let first = backend
            .compile_function(&fns[0])
            .expect("first compile");
        let blocks = first.count_basic_blocks();
        assert!(blocks > 0, "compiled function must have a body");
        backend
            .compile_function(&fns[0])
            .expect("repeat compile");
        assert_eq!(
            first.count_basic_blocks(),
            blocks,
            "recompiling the same declaration must not append a second entry block"
        );
    }

    #[test]
    fn local_variable_recursion_gets_a_trampoline() {
        let fns = parse_functions(
            "fn loopTail(n: int): int { \
                if (n <= 0) { return 0; } \
                let next: int = n - 1; \
                return loopTail(next); \
             } \
             public fn main(): void {}",
        );
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "test");
        for f in &fns {
            backend.function_decls.insert(f.name.clone(), f.clone());
        }
        backend.compile_function(&fns[0]).expect("compile loopTail");
        let ir = backend.module.print_to_string().to_string();
        assert!(
            ir.contains("tco.body"),
            "a local-read self call must get a trampoline, got:\n{}",
            ir
        );
        assert!(
            !ir.contains("call i32 @loopTail("),
            "the self call must be lowered to a loop, got:\n{}",
            ir
        );
    }

    #[test]
    fn class_without_an_interface_method_keeps_a_null_vtable_slot() {
        let source = r#"
            interface Runner {
                fn run(): void;
            }
            public class Idle implements Runner {
                public fn init() {}
            }
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let program = crate::parser::parse(tokens).expect("parse");
        let context = inkwell::context::Context::create();
        let mut backend = LlvmBackend::new(&context, "missing_iface_method");
        backend.declare_natives();

        let iface = program
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Interface(i) => Some(i.clone()),
                _ => None,
            })
            .expect("interface");
        let class = program
            .declarations
            .iter()
            .find_map(|d| match d {
                Declaration::Class(c) => Some(c.clone()),
                _ => None,
            })
            .expect("class");
        backend
            .compile_interface_decl(&iface)
            .expect("compile interface");
        backend
            .class_decls
            .insert(class.name.clone(), class.clone());
        backend
            .compile_class_decl(&class)
            .expect("compile class");
        backend
            .build_interface_vtables_for_class(&class, std::slice::from_ref(&iface))
            .expect("a missing interface method must not abort codegen");

        assert!(backend
            .interface_vtables
            .contains_key(&("Runner".to_string(), "Idle".to_string())));
        let ir = backend.module.print_to_string().to_string();
        assert!(ir.contains("_ivtable_Runner_Idle"), "{}", ir);
        assert!(!ir.contains("Runner_default_run"), "{}", ir);
    }

    #[test]
    fn duplicate_class_names_get_distinct_aliases_and_module_scoped_references() {
        let source = r#"
            public class Dup {
                public int x;
                public fn get(): int { return 1; }
            }
            public class Dup {
                public string y;
                public fn get(): string { return "s"; }
            }
            public fn useA(): Dup { return new Dup(); }
        "#;
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let program = crate::parser::parse(tokens).expect("parse");
        let mut all = program.declarations;
        // First two declarations belong to module "a", the function to "b".
        let module_ids = vec!["a".to_string(), "a".to_string(), "b".to_string()];
        let mut imports: HashMap<String, Vec<String>> = HashMap::new();
        imports.insert("b".to_string(), vec!["a".to_string()]);

        rewrite_duplicate_class_names(&mut all, &module_ids, &imports);

        let class_names: Vec<String> = all
            .iter()
            .filter_map(|d| match d {
                Declaration::Class(c) => Some(c.name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(class_names, vec!["Dup".to_string(), "Dup__du2".to_string()]);
        // `useA` lives in module "b", which imports "a"; with two same-named
        // classes there it binds to the first one, matching the VM's runtime
        // class lookup while both declarations still compile under distinct
        // symbols.
        let ret = all
            .iter()
            .find_map(|d| match d {
                Declaration::Function(f) if f.name == "useA" => f.return_type.clone(),
                _ => None,
            })
            .expect("useA return type");
        assert_eq!(ret.name(), "Dup");
    }
}


