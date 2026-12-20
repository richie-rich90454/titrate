// Monomorphization: name mangling, type substitution, instantiation

use std::collections::HashMap;

use crate::ast;
use super::Compiler;

impl Compiler {
    /// Generate a mangled name for a generic specialization.
    /// E.g. mangle_name("Box", [int]) → "Box__int"
    pub(crate) fn mangle_name(base: &str, type_args: &[ast::Type]) -> String {
        if type_args.is_empty() {
            return base.to_string();
        }
        let mut name = base.to_string();
        for arg in type_args {
            name.push_str("__");
            name.push_str(&Self::type_to_mangle_string(arg));
        }
        name
    }

    fn type_to_mangle_string(ty: &ast::Type) -> String {
        match ty {
            ast::Type::Named { name, params } => {
                if params.is_empty() {
                    name.clone()
                } else {
                    let mut s = name.clone();
                    for p in params {
                        s.push_str("__");
                        s.push_str(&Self::type_to_mangle_string(p));
                    }
                    s
                }
            }
            ast::Type::Ref(inner) => format!("Ref_{}", Self::type_to_mangle_string(inner)),
            ast::Type::MutRef(inner) => format!("MutRef_{}", Self::type_to_mangle_string(inner)),
            ast::Type::Tuple(types) => {
                let inner: Vec<String> = types.iter().map(Self::type_to_mangle_string).collect();
                format!("Tuple_{}", inner.join("_"))
            }
        }
    }

    /// Substitute type parameters with concrete types.
    /// E.g. if type_args = {"T": int}, then T → int, Owned<T> → Owned<int>.
    pub(crate) fn substitute_type(ty: &ast::Type, type_args: &HashMap<String, ast::Type>) -> ast::Type {
        match ty {
            ast::Type::Named { name, params } => {
                // If this is a simple type parameter reference, substitute it.
                if params.is_empty() {
                    if let Some(concrete) = type_args.get(name) {
                        return concrete.clone();
                    }
                }
                // Otherwise, recursively substitute in params.
                let new_params: Vec<ast::Type> = params
                    .iter()
                    .map(|p| Self::substitute_type(p, type_args))
                    .collect();
                ast::Type::Named {
                    name: name.clone(),
                    params: new_params,
                }
            }
            ast::Type::Ref(inner) => {
                ast::Type::Ref(Box::new(Self::substitute_type(inner, type_args)))
            }
            ast::Type::MutRef(inner) => {
                ast::Type::MutRef(Box::new(Self::substitute_type(inner, type_args)))
            }
            ast::Type::Tuple(types) => {
                let new_types: Vec<ast::Type> = types
                    .iter()
                    .map(|t| Self::substitute_type(t, type_args))
                    .collect();
                ast::Type::Tuple(new_types)
            }
        }
    }

    pub(super) fn substitute_expr(expr: &ast::Expr, type_args: &HashMap<String, ast::Type>) -> ast::Expr {
        match expr {
            ast::Expr::Literal(lit, span) => ast::Expr::Literal(lit.clone(), *span),
            ast::Expr::Identifier(name, span) => ast::Expr::Identifier(name.clone(), *span),
            ast::Expr::Binary(left, op, right, span) => ast::Expr::Binary(
                Box::new(Self::substitute_expr(left, type_args)),
                op.clone(),
                Box::new(Self::substitute_expr(right, type_args)),
                *span,
            ),
            ast::Expr::Unary(op, operand, span) => ast::Expr::Unary(
                op.clone(),
                Box::new(Self::substitute_expr(operand, type_args)),
                *span,
            ),
            ast::Expr::Call(callee, args, type_args_in_call, span) => ast::Expr::Call(
                Box::new(Self::substitute_expr(callee, type_args)),
                args.iter().map(|a| Self::substitute_expr(a, type_args)).collect(),
                type_args_in_call
                    .iter()
                    .map(|t| Self::substitute_type(t, type_args))
                    .collect(),
                *span,
            ),
            ast::Expr::MemberAccess(obj, member, span) => ast::Expr::MemberAccess(
                Box::new(Self::substitute_expr(obj, type_args)),
                member.clone(),
                *span,
            ),
            ast::Expr::Index(obj, index, span) => ast::Expr::Index(
                Box::new(Self::substitute_expr(obj, type_args)),
                Box::new(Self::substitute_expr(index, type_args)),
                *span,
            ),
            ast::Expr::New(typ, args, span) => ast::Expr::New(
                Self::substitute_type(typ, type_args),
                args.iter().map(|a| Self::substitute_expr(a, type_args)).collect(),
                *span,
            ),
            ast::Expr::This(span) => ast::Expr::This(*span),
            ast::Expr::Super(span) => ast::Expr::Super(*span),
            ast::Expr::OwnedDeref(inner, span) => ast::Expr::OwnedDeref(
                Box::new(Self::substitute_expr(inner, type_args)),
                *span,
            ),
            ast::Expr::OwnedBox(typ, inner, span) => ast::Expr::OwnedBox(
                Self::substitute_type(typ, type_args),
                Box::new(Self::substitute_expr(inner, type_args)),
                *span,
            ),
            ast::Expr::RegionAlloc(typ, init, span) => ast::Expr::RegionAlloc(
                Self::substitute_type(typ, type_args),
                Box::new(Self::substitute_expr(init, type_args)),
                *span,
            ),
            ast::Expr::RefExpr(inner, kind, span) => ast::Expr::RefExpr(
                Box::new(Self::substitute_expr(inner, type_args)),
                kind.clone(),
                *span,
            ),
            ast::Expr::UnsafeBlock(block, span) | ast::Expr::RegionBlock(block, span) => ast::Expr::UnsafeBlock(
                block.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                *span,
            ),
            ast::Expr::ErrorPropagation(inner, span) => ast::Expr::ErrorPropagation(
                Box::new(Self::substitute_expr(inner, type_args)),
                *span,
            ),
            ast::Expr::Await(inner, span) => ast::Expr::Await(
                Box::new(Self::substitute_expr(inner, type_args)),
                *span,
            ),
            ast::Expr::Cast(inner, target_type, span) => ast::Expr::Cast(
                Box::new(Self::substitute_expr(inner, type_args)),
                Self::substitute_type(target_type, type_args),
                *span,
            ),
            ast::Expr::Is(inner, target_type, span) => ast::Expr::Is(
                Box::new(Self::substitute_expr(inner, type_args)),
                Self::substitute_type(target_type, type_args),
                *span,
            ),
            ast::Expr::StaticCall { class_name, method, args, span } => ast::Expr::StaticCall {
                class_name: class_name.clone(),
                method: method.clone(),
                args: args.iter().map(|a| Self::substitute_expr(a, type_args)).collect(),
                span: *span,
            },
            ast::Expr::Assign(target, value, span) => ast::Expr::Assign(
                Box::new(Self::substitute_expr(target, type_args)),
                Box::new(Self::substitute_expr(value, type_args)),
                *span,
            ),
            ast::Expr::Unit(span) => ast::Expr::Unit(*span),
            ast::Expr::Closure {
                params,
                return_type,
                body,
                expr,
                captured_vars,
                span,
            } => ast::Expr::Closure {
                params: params.iter().map(|(n, t)| (n.clone(), Self::substitute_type(t, type_args))).collect(),
                return_type: Self::substitute_type(return_type, type_args),
                body: body.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                expr: expr.as_ref().map(|e| Box::new(Self::substitute_expr(e, type_args))),
                captured_vars: captured_vars.clone(),
                span: *span,
            },
            ast::Expr::Tuple(elements, span) => ast::Expr::Tuple(
                elements.iter().map(|e| Self::substitute_expr(e, type_args)).collect(),
                *span,
            ),
            ast::Expr::Range(start, end, span) => ast::Expr::Range(
                Box::new(Self::substitute_expr(start, type_args)),
                Box::new(Self::substitute_expr(end, type_args)),
                *span,
            ),
            ast::Expr::RangeInclusive(start, end, span) => ast::Expr::RangeInclusive(
                Box::new(Self::substitute_expr(start, type_args)),
                Box::new(Self::substitute_expr(end, type_args)),
                *span,
            ),
            ast::Expr::Ternary { condition, then_expr, else_expr, span } => ast::Expr::Ternary {
                condition: Box::new(Self::substitute_expr(condition, type_args)),
                then_expr: Box::new(Self::substitute_expr(then_expr, type_args)),
                else_expr: Box::new(Self::substitute_expr(else_expr, type_args)),
                span: *span,
            },
        }
    }

    pub(crate) fn substitute_stmt(stmt: &ast::Stmt, type_args: &HashMap<String, ast::Type>) -> ast::Stmt {
        match stmt {
            ast::Stmt::VarDecl(var_decl) => {
                ast::Stmt::VarDecl(Self::substitute_var_decl(var_decl, type_args))
            }
            ast::Stmt::ConstDecl(var_decl) => {
                ast::Stmt::ConstDecl(Self::substitute_var_decl(var_decl, type_args))
            }
            ast::Stmt::Expr(expr) => {
                ast::Stmt::Expr(Self::substitute_expr(expr, type_args))
            }
            ast::Stmt::If(if_stmt) => ast::Stmt::If(ast::IfStmt {
                condition: Self::substitute_expr(&if_stmt.condition, type_args),
                then_branch: if_stmt.then_branch.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                else_branch: if_stmt.else_branch.as_ref().map(|b| b.iter().map(|s| Self::substitute_stmt(s, type_args)).collect()),
                span: if_stmt.span,
            }),
            ast::Stmt::While(while_stmt) => ast::Stmt::While(ast::WhileStmt {
                condition: Self::substitute_expr(&while_stmt.condition, type_args),
                body: while_stmt.body.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                span: while_stmt.span,
            }),
            ast::Stmt::DoWhile(do_while_stmt) => ast::Stmt::DoWhile(ast::DoWhileStmt {
                body: do_while_stmt.body.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                condition: Self::substitute_expr(&do_while_stmt.condition, type_args),
                span: do_while_stmt.span,
            }),
            ast::Stmt::WhileLet(while_let_stmt) => ast::Stmt::WhileLet(ast::WhileLetStmt {
                var_name: while_let_stmt.var_name.clone(),
                expr: Self::substitute_expr(&while_let_stmt.expr, type_args),
                body: while_let_stmt.body.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                span: while_let_stmt.span,
            }),
            ast::Stmt::For(for_stmt) => ast::Stmt::For(ast::ForStmt {
                var: for_stmt.var.clone(),
                iterable: Self::substitute_expr(&for_stmt.iterable, type_args),
                body: for_stmt.body.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                span: for_stmt.span,
            }),
            ast::Stmt::CFor(cfor_stmt) => ast::Stmt::CFor(ast::CForStmt {
                init: cfor_stmt.init.as_ref().map(|s| Box::new(Self::substitute_stmt(s, type_args))),
                condition: cfor_stmt.condition.as_ref().map(|e| Self::substitute_expr(e, type_args)),
                increment: cfor_stmt.increment.as_ref().map(|e| Self::substitute_expr(e, type_args)),
                body: cfor_stmt.body.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                span: cfor_stmt.span,
            }),
            ast::Stmt::Return(expr) => {
                ast::Stmt::Return(expr.as_ref().map(|e| Self::substitute_expr(e, type_args)))
            }
            ast::Stmt::Break => ast::Stmt::Break,
            ast::Stmt::Continue => ast::Stmt::Continue,
            ast::Stmt::Switch(switch_stmt) => ast::Stmt::Switch(ast::SwitchStmt {
                expr: Self::substitute_expr(&switch_stmt.expr, type_args),
                cases: switch_stmt.cases.iter().map(|c| ast::Case {
                    pattern: c.pattern.clone(),
                    body: c.body.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                }).collect(),
                default: switch_stmt.default.as_ref().map(|b| b.iter().map(|s| Self::substitute_stmt(s, type_args)).collect()),
                span: switch_stmt.span,
            }),
            ast::Stmt::With(with_stmt) => ast::Stmt::With(ast::WithStmt {
                resource_expr: Self::substitute_expr(&with_stmt.resource_expr, type_args),
                var_name: with_stmt.var_name.clone(),
                var_type: with_stmt.var_type.as_ref().map(|t| Self::substitute_type(t, type_args)),
                body: with_stmt.body.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                span: with_stmt.span,
            }),
            ast::Stmt::Block(block) => {
                ast::Stmt::Block(block.iter().map(|s| Self::substitute_stmt(s, type_args)).collect())
            }
            ast::Stmt::TupleDestructure { names, expr, mutable, span } => {
                ast::Stmt::TupleDestructure {
                    names: names.clone(),
                    expr: Self::substitute_expr(expr, type_args),
                    mutable: *mutable,
                    span: *span,
                }
            }
            ast::Stmt::Throw(expr, span) => {
                ast::Stmt::Throw(Self::substitute_expr(expr, type_args), *span)
            }
            ast::Stmt::TryCatch { try_block, catch_var, catch_var_type, catch_block, span } => {
                ast::Stmt::TryCatch {
                    try_block: try_block.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                    catch_var: catch_var.clone(),
                    catch_var_type: catch_var_type.as_ref().map(|t| Self::substitute_type(t, type_args)),
                    catch_block: catch_block.iter().map(|s| Self::substitute_stmt(s, type_args)).collect(),
                    span: *span,
                }
            }
        }
    }

    pub(super) fn substitute_var_decl(var_decl: &ast::VarDecl, type_args: &HashMap<String, ast::Type>) -> ast::VarDecl {
        ast::VarDecl {
            name: var_decl.name.clone(),
            typ: var_decl.typ.as_ref().map(|t| Self::substitute_type(t, type_args)),
            init: var_decl.init.as_ref().map(|e| Self::substitute_expr(e, type_args)),
            mutable: var_decl.mutable,
            span: var_decl.span,
        }
    }

    pub(crate) fn substitute_class_member(member: &ast::ClassMember, type_args: &HashMap<String, ast::Type>) -> ast::ClassMember {
        match member {
            ast::ClassMember::Field(field_decl) => {
                ast::ClassMember::Field(ast::FieldDecl {
                    access: field_decl.access.clone(),
                    name: field_decl.name.clone(),
                    typ: Self::substitute_type(&field_decl.typ, type_args),
                    init: field_decl.init.as_ref().map(|e| Self::substitute_expr(e, type_args)),
                    span: field_decl.span,
                })
            }
            ast::ClassMember::Method(method_decl) => {
                ast::ClassMember::Method(Self::substitute_method_decl(method_decl, type_args))
            }
            ast::ClassMember::Constructor(ctor_decl) => {
                ast::ClassMember::Constructor(Self::substitute_method_decl(ctor_decl, type_args))
            }
        }
    }

    pub(super) fn substitute_method_decl(method_decl: &ast::MethodDecl, type_args: &HashMap<String, ast::Type>) -> ast::MethodDecl {
        let specialized_params: Vec<ast::Param> = method_decl.params.iter()
            .map(|p| ast::Param {
                name: p.name.clone(),
                typ: Self::substitute_type(&p.typ, type_args),
            })
            .collect();

        let specialized_return_type = method_decl.return_type.as_ref()
            .map(|t| Self::substitute_type(t, type_args));

        let specialized_body: Vec<ast::Stmt> = method_decl.body.iter()
            .map(|s| Self::substitute_stmt(s, type_args))
            .collect();

        ast::MethodDecl {
            access: method_decl.access.clone(),
            name: method_decl.name.clone(),
            type_params: method_decl.type_params.clone(),
            params: specialized_params,
            return_type: specialized_return_type,
            body: specialized_body,
            where_clause: method_decl.where_clause.clone(),
            span: method_decl.span,
        }
    }

    /// Check that a concrete type satisfies a constraint (e.g. `T: Display`).
    pub(crate) fn check_constraint(&self, concrete_type: &ast::Type, constraint: &ast::Type) -> Result<(), String> {
        let type_name = concrete_type.name();
        let constraint_name = constraint.name();

        match constraint_name {
            "Display" => {
                match type_name {
                    "int" | "long" | "byte" | "short" | "vast" | "uvast" |
                    "float" | "double" | "half" | "quad" |
                    "bool" | "char" | "string" => Ok(()),
                    _ => {
                        // Check if the class implements Display
                        // For now, accept all class types (they all have toString)
                        Ok(())
                    }
                }
            }
            "Numeric" => {
                match type_name {
                    "int" | "long" | "byte" | "short" | "vast" | "uvast" |
                    "float" | "double" | "half" | "quad" => Ok(()),
                    _ => Err(format!(
                        "Type '{}' does not satisfy constraint 'Numeric'",
                        type_name
                    )),
                }
            }
            "Comparable" => {
                match type_name {
                    "int" | "long" | "byte" | "short" | "vast" | "uvast" |
                    "float" | "double" | "half" | "quad" |
                    "char" | "string" => Ok(()),
                    _ => {
                        // Check if the class implements Comparable
                        Ok(())
                    }
                }
            }
            _ => {
                // Unknown constraint - accept for forward compatibility
                Ok(())
            }
        }
    }

    /// Find the index in `generic_functions` of the overload of `base_name`
    /// whose parameter count matches `arity`.  Falls back to the first
    /// registered overload if no arity match is found (preserving previous
    /// behaviour for non-overloaded generics).
    pub(super) fn find_generic_function_by_arity(&self, base_name: &str, arity: usize) -> Option<usize> {
        let mut first: Option<usize> = None;
        let mut arity_match: Option<usize> = None;
        for (i, f) in self.generic_functions.iter().enumerate() {
            if f.name == base_name {
                if first.is_none() {
                    first = Some(i);
                }
                if f.params.len() == arity {
                    arity_match = Some(i);
                    break;
                }
            }
        }
        arity_match.or(first)
    }

    /// Instantiate a generic function with concrete type arguments.
    /// Returns the function index of the specialized function.
    /// `call_arity` is used to select the correct overload when multiple
    /// generic functions share the same base name (e.g. `pformat<T>(obj: T)`
    /// with 1 arg vs `pformat<T>(obj: T, indent: int, width: int)` with 3 args).
    #[allow(dead_code)]
    pub(super) fn instantiate_generic_function(&mut self, base_name: &str, type_args: &[ast::Type], call_arity: usize) -> Result<u16, String> {
        let base_mangled = Self::mangle_name(base_name, type_args);
        // Include arity in the cache key and function name so that multiple
        // overloads of the same generic function (same type args, different
        // parameter counts) get distinct entries in function_map and mono_cache.
        let mangled = format!("{}_a{}", base_mangled, call_arity);

        // Check cache.
        if let Some(&idx) = self.mono_cache.get(&mangled) {
            return Ok(idx);
        }

        // Find the generic function declaration, preferring the overload
        // whose parameter count matches the call arity.
        let generic_idx = self.find_generic_function_by_arity(base_name, call_arity)
            .ok_or_else(|| format!("Generic function '{}' not found", base_name))?;
        let generic_fn = self.generic_functions[generic_idx].clone();

        if type_args.len() != generic_fn.type_params.len() {
            return Err(format!(
                "Generic function '{}' expects {} type argument(s), got {}",
                base_name, generic_fn.type_params.len(), type_args.len()
            ));
        }

        // Build type_args map.
        let type_args_map: HashMap<String, ast::Type> = generic_fn.type_params.iter()
            .zip(type_args.iter())
            .map(|(tp, arg)| (tp.name.clone(), arg.clone()))
            .collect();

        // Check constraints from type_params.
        for tp in &generic_fn.type_params {
            if let Some(ref constraint) = tp.constraint {
                if let Some(concrete) = type_args_map.get(&tp.name) {
                    self.check_constraint(concrete, constraint)?;
                }
            }
        }

        // Check constraints from where_clause.
        for tp in &generic_fn.where_clause {
            if let Some(ref constraint) = tp.constraint {
                if let Some(concrete) = type_args_map.get(&tp.name) {
                    self.check_constraint(concrete, constraint)?;
                }
            }
        }

        // Substitute types in the function declaration.
        let specialized_params: Vec<ast::Param> = generic_fn.params.iter()
            .map(|p| ast::Param {
                name: p.name.clone(),
                typ: Self::substitute_type(&p.typ, &type_args_map),
            })
            .collect();

        let specialized_return_type = generic_fn.return_type.as_ref()
            .map(|t| Self::substitute_type(t, &type_args_map));

        let specialized_body: Vec<ast::Stmt> = generic_fn.body.iter()
            .map(|s| Self::substitute_stmt(s, &type_args_map))
            .collect();

        let specialized_fn = ast::FnDecl {
            access: generic_fn.access.clone(),
            name: mangled.clone(),
            type_params: vec![],
            params: specialized_params,
            is_async: generic_fn.is_async,
            return_type: specialized_return_type,
            body: specialized_body,
            sugar: generic_fn.sugar,
            where_clause: vec![],
            span: generic_fn.span,
        };

        // Register the specialized function.
        let fn_idx = u16::try_from(self.functions.len())
            .map_err(|_| format!("Too many functions ({} > 65535)", self.functions.len()))?;
        self.function_map.insert(mangled.clone(), fn_idx);
        let param_types: Vec<String> = specialized_fn.params.iter()
            .map(|p| p.typ.name().to_string())
            .collect();
        self.functions.push(super::FunctionDef {
            name: mangled.clone(),
            arity: specialized_fn.params.len(),
            chunk: super::Chunk::new(),
            is_method: false,
            is_constructor: false,
            local_count: 0,
            param_types,
        });

        // Cache the result before compiling the body so that recursive
        // generic instantiations (e.g. deepCopy<T> calling deepCopyList<T>
        // which calls deepCopy<T>) resolve to the in-progress specialization
        // instead of re-entering instantiation infinitely.
        self.mono_cache.insert(mangled.clone(), fn_idx);

        // Compile the specialized function body in the context of its defining
        // module so that private module helpers (e.g. _quickSort) resolve.
        let saved_module = self.current_module.clone();
        if let Some(pos) = base_name.rfind('.') {
            self.current_module = base_name[..pos].to_string();
        }
        self.compile_function(&specialized_fn)?;
        self.current_module = saved_module;

        Ok(fn_idx)
    }

    /// Instantiate a generic class with concrete type arguments.
    /// Returns the class index of the specialized class.
    pub(super) fn instantiate_generic_class(&mut self, base_name: &str, type_args: &[ast::Type]) -> Result<u16, String> {
        let mangled = Self::mangle_name(base_name, type_args);

        // Check cache.
        if let Some(&idx) = self.mono_cache.get(&mangled) {
            return Ok(idx);
        }

        // Find the generic class declaration.
        let generic_idx = *self.generic_class_map.get(base_name)
            .ok_or_else(|| format!("Generic class '{}' not found", base_name))?;
        let generic_class = self.generic_classes[generic_idx].clone();

        if type_args.len() != generic_class.type_params.len() {
            return Err(format!(
                "Generic class '{}' expects {} type argument(s), got {}",
                base_name, generic_class.type_params.len(), type_args.len()
            ));
        }

        // Build type_args map.
        let type_args_map: HashMap<String, ast::Type> = generic_class.type_params.iter()
            .zip(type_args.iter())
            .map(|(tp, arg)| (tp.name.clone(), arg.clone()))
            .collect();

        // Check constraints.
        for tp in &generic_class.type_params {
            if let Some(ref constraint) = tp.constraint {
                if let Some(concrete) = type_args_map.get(&tp.name) {
                    self.check_constraint(concrete, constraint)?;
                }
            }
        }

        // Substitute types in class members.
        let specialized_members: Vec<ast::ClassMember> = generic_class.members.iter()
            .map(|m| Self::substitute_class_member(m, &type_args_map))
            .collect();

        let specialized_parent = generic_class.parent.as_ref()
            .map(|t| Self::substitute_type(t, &type_args_map));

        let specialized_ifaces: Vec<ast::Type> = generic_class.ifaces.iter()
            .map(|t| Self::substitute_type(t, &type_args_map))
            .collect();

        let specialized_class = ast::ClassDecl {
            name: mangled.clone(),
            type_params: vec![],
            parent: specialized_parent,
            ifaces: specialized_ifaces,
            members: specialized_members,
            span: generic_class.span,
        };

        // Register the specialized class.
        self.register_class(&specialized_class)?;

        // Get the class index and cache it BEFORE compiling methods.
        // This prevents infinite recursion when a generic class method
        // instantiates the same generic class with different type arguments
        // that eventually cycle back (e.g. Pair<F,S>.swap() → Pair<S,F>).
        let class_idx = *self.class_map.get(&mangled).unwrap();
        self.mono_cache.insert(mangled, class_idx);

        // Link the specialized parent so super calls dispatch.
        if let Some(ref parent_ty) = specialized_class.parent.clone() {
            self.instantiate_parent_link(class_idx, parent_ty)?;
        }

        // Compile the specialized class methods under the original defining
        // module so that module-level globals (e.g. private registries) resolve
        // correctly. Without this, a generic class instantiated from another
        // module would look up globals in the instantiating module's namespace.
        let saved_module = self.current_module.clone();
        if let Some(dot_idx) = base_name.rfind('.') {
            self.current_module = base_name[..dot_idx].to_string();
        }
        let result = self.compile_class_methods(&specialized_class);
        self.current_module = saved_module;
        result?;

        Ok(class_idx)
    }

    /// Link `class_idx` to its parent class, instantiating generic parents
    /// recursively with the given (already substituted) type arguments.
    /// Concrete parents are resolved by exact then suffix name match, so
    /// cross-module parents missed at registration time still link.
    /// Unresolvable parents are left alone; super calls then fail with an
    /// honest error instead of dispatching nowhere.
    pub(super) fn instantiate_parent_link(
        &mut self,
        class_idx: u16,
        parent_ty: &ast::Type,
    ) -> Result<(), String> {
        let pname = parent_ty.name().to_string();
        if parent_ty.params().is_empty() {
            let direct = self.class_map.get(&pname).copied().or_else(|| {
                let suffix = format!(".{}", pname);
                self.class_map
                    .keys()
                    .find(|k| k.ends_with(&suffix))
                    .and_then(|k| self.class_map.get(k).copied())
            });
            if let Some(pi) = direct {
                self.classes[class_idx as usize].parent = Some(pi);
            }
            return Ok(());
        }
        let base = if self.generic_class_map.contains_key(&pname) {
            Some(pname.clone())
        } else {
            let suffix = format!(".{}", pname);
            self.generic_class_map
                .keys()
                .find(|k| k.ends_with(&suffix))
                .cloned()
        };
        if let Some(b) = base {
            let pi = self.instantiate_generic_class(&b, parent_ty.params())?;
            self.classes[class_idx as usize].parent = Some(pi);
        }
        Ok(())
    }
}
