// Statement compilation

use crate::ast;
use super::super::opcodes::OpCode;
use super::Compiler;

impl Compiler {
    // -----------------------------------------------------------------------
    // Second-pass compilation
    // -----------------------------------------------------------------------

    pub(super) fn compile_function(&mut self, fn_decl: &ast::FnDecl) -> Result<(), String> {
        // For overloaded functions (same name, different arity),
        // function_map only stores the last registration, so we search
        // self.functions for ALL entries matching the name and arity.
        let target_arity = fn_decl.params.len();
        let matching_indices: Vec<u16> = self.functions.iter().enumerate()
            .filter(|(_, f)| f.name == fn_decl.name && f.arity == target_arity)
            .map(|(i, _)| i as u16)
            .collect();
        if matching_indices.is_empty() {
            return Err(format!("Function '{}' not registered", fn_decl.name));
        }
        for &fn_idx in &matching_indices {
            let saved_function = self.current_function;
            let saved_locals = std::mem::take(&mut self.locals);
            let saved_local_count = self.local_count;
            let saved_scope_depth = self.scope_depth;
            let saved_handler_depth = self.handler_depth;
            let saved_tail_call = self.tail_call;
            let saved_cleanup_scope_depth = self.cleanup_scope_depth;

            self.current_function = fn_idx as usize;
            self.locals.clear();
            self.local_count = 0;
            self.scope_depth = 0;
            self.handler_depth = 0;
            self.tail_call = false;
            self.cleanup_scope_depth = 0;

            self.begin_scope();

            // Parameters become local variables (slot 0, 1, 2, ...).
            for param in &fn_decl.params {
                let param_type = self.type_to_inferred(&param.typ);
                self.declare_local_typed(&param.name, param_type)?;
            }

            self.compile_block(&fn_decl.body)?;

            // Ensure every function ends with RET.
            self.emit_opcode(OpCode::PUSH_VOID, 0);
            self.emit_opcode(OpCode::RET, 0);

            self.end_scope();

            // Store the number of local slots needed by this function.
            self.functions[fn_idx as usize].local_count = self.local_count;

            self.current_function = saved_function;
            self.locals = saved_locals;
            self.local_count = saved_local_count;
            self.scope_depth = saved_scope_depth;
            self.handler_depth = saved_handler_depth;
            self.tail_call = saved_tail_call;
            self.cleanup_scope_depth = saved_cleanup_scope_depth;
        }

        Ok(())
    }

    pub(super) fn compile_class_methods(&mut self, class_decl: &ast::ClassDecl) -> Result<(), String> {
        let class_idx = *self
            .class_map
            .get(&class_decl.name)
            .ok_or_else(|| format!("Class '{}' not registered", class_decl.name))?;

        let saved_class = self.current_class;
        self.current_class = Some(class_idx);

        // Compile field initialisers.
        // Each field with an init expression gets its own Chunk stored in
        // the class's `field_inits` slot. The VM executes these chunks
        // during `exec_new` to populate the instance's fields before the
        // constructor runs.
        for member in &class_decl.members {
            if let ast::ClassMember::Field(field_decl) = member {
                if let Some(ref init_expr) = field_decl.init {
                    // Compile the init expression into a temporary function
                    // so we can use the standard compile_expr machinery,
                    // then move the compiled chunk into the class's
                    // `field_inits` slot (replacing the placeholder).
                    let temp_fn_idx = u16::try_from(self.functions.len())
                        .map_err(|_| format!("Too many functions ({} > 65535)", self.functions.len()))?;
                    self.functions.push(super::FunctionDef {
                        name: format!("<init_{}>", field_decl.name),
                        arity: 0,
                        chunk: super::Chunk::new(),
                        is_method: false,
                        is_constructor: false,
                        local_count: 0,
                        param_types: Vec::new(),
                    });

                    let saved_fn = self.current_function;
                    let saved_locals = std::mem::take(&mut self.locals);
                    let saved_local_count = self.local_count;
                    let saved_scope_depth = self.scope_depth;

                    self.current_function = temp_fn_idx as usize;
                    self.locals.clear();
                    self.local_count = 0;
                    self.scope_depth = 0;

                    self.begin_scope();
                    self.compile_expr(init_expr)?;
                    self.emit_opcode(OpCode::RET, 0);
                    self.end_scope();

                    self.functions[temp_fn_idx as usize].local_count = self.local_count;

                    self.current_function = saved_fn;
                    self.locals = saved_locals;
                    self.local_count = saved_local_count;
                    self.scope_depth = saved_scope_depth;

                    // Move the compiled chunk out of the temp function and
                    // into the matching field_inits slot on the class.
                    let compiled_chunk = std::mem::take(
                        &mut self.functions[temp_fn_idx as usize].chunk,
                    );
                    self.functions.pop();

                    let class_idx_usize = class_idx as usize;
                    let slot = self.classes[class_idx_usize]
                        .field_inits
                        .iter_mut()
                        .find(|(n, _)| n == &field_decl.name);
                    if let Some(s) = slot {
                        s.1 = compiled_chunk;
                    }
                }
            }
        }

        // Compile each method body.
        for member in &class_decl.members {
            match member {
                ast::ClassMember::Method(method_decl) => {
                    // Look up the method's function index by name AND arity.
                    // The class vtable stores a Vec<u16> per name to support
                    // overloaded methods (same name, different arity or params).
                    // When multiple overloads share the same arity, disambiguate
                    // by matching parameter type names so each overload's body
                    // is compiled into its own chunk.
                    let target_arity = if method_decl.params.first().is_some_and(|p| p.name == "self") {
                        method_decl.params.len() - 1
                    } else {
                        method_decl.params.len()
                    };
                    let target_param_types: Vec<String> = method_decl.params.iter()
                        .filter(|p| p.name != "self")
                        .map(|p| p.typ.name().to_string())
                        .collect();
                    let method_fn_idx = self
                        .classes
                        .get(class_idx as usize)
                        .and_then(|c| c.methods.get(&method_decl.name))
                        .and_then(|indices| {
                            // First pass: match arity AND param_types exactly.
                            let exact = indices.iter().copied().find(|&idx| {
                                let f = &self.functions[idx as usize];
                                f.arity == target_arity
                                    && f.param_types == target_param_types
                            });
                            if exact.is_some() {
                                return exact;
                            }
                            // Second pass: match arity only (e.g. param_types
                            // were not populated for legacy code paths). Pick
                            // the first uncompiled candidate (empty chunk) so
                            // each overload's body lands in a distinct slot.
                            let by_arity_empty = indices.iter().copied().find(|&idx| {
                                let f = &self.functions[idx as usize];
                                f.arity == target_arity && f.chunk.code.is_empty()
                            });
                            if by_arity_empty.is_some() {
                                return by_arity_empty;
                            }
                            // Final fallback: first arity match.
                            indices.iter().copied().find(|&idx| {
                                self.functions[idx as usize].arity == target_arity
                            })
                        })
                        .ok_or_else(|| {
                            format!(
                                "Method '{}' with arity {} not found in class '{}'",
                                method_decl.name, target_arity, class_decl.name
                            )
                        })?;

                    self.compile_method_body(
                        method_fn_idx as usize,
                        &method_decl.params,
                        &method_decl.body,
                    )?;
                }
                ast::ClassMember::Constructor(ctor_decl) => {
                    // Find the constructor function entry by matching arity.
                    // The class may have multiple constructors (overloaded by
                    // arity).  Each was registered with name "<class>.<init>"
                    // and the corresponding arity during register_class.
                    let class_name = &class_decl.name;
                    let ctor_pattern = format!("{}.<init>", class_name);
                    let ctor_arity = ctor_decl.params.len();
                    let ctor_fn_idx = self.functions.iter().enumerate()
                        .find(|(_, f)| f.name == ctor_pattern && f.arity == ctor_arity)
                        .map(|(i, _)| i as u16)
                        .or_else(|| {
                            self.classes.get(class_idx as usize)
                                .and_then(|c| c.constructor)
                        })
                        .ok_or_else(|| {
                            format!("Constructor not found in class '{}'", class_decl.name)
                        })?;

                    self.compile_method_body(
                        ctor_fn_idx as usize,
                        &ctor_decl.params,
                        &ctor_decl.body,
                    )?;
                }
                ast::ClassMember::Field(_) => {}
            }
        }

        // Inherit interface default methods the class does not override.
        // An explicit class method (any overload of the name) always wins.
        let class_name = self.classes[class_idx as usize].name.clone();
        let iface_names: Vec<String> = class_decl
            .ifaces
            .iter()
            .map(|t| t.name().to_string())
            .collect();
        for iface_name in &iface_names {
            let idecl = match self.interfaces.get(iface_name).cloned().or_else(|| {
                let suffix = format!(".{}", iface_name);
                self.interfaces
                    .iter()
                    .find(|(k, _)| k.ends_with(&suffix))
                    .map(|(_, v)| v.clone())
            }) {
                Some(d) => d,
                None => continue,
            };
            for sig in &idecl.methods {
                let Some(ref body) = sig.body else {
                    continue;
                };
                if self.classes[class_idx as usize]
                    .methods
                    .contains_key(&sig.name)
                {
                    continue;
                }
                let fn_idx = u16::try_from(self.functions.len())
                    .map_err(|_| format!("Too many functions ({} > 65535)", self.functions.len()))?;
                let param_types: Vec<String> = sig
                    .params
                    .iter()
                    .map(|p| p.typ.name().to_string())
                    .collect();
                self.functions.push(super::FunctionDef {
                    name: format!("{}.{}", class_name, sig.name),
                    arity: sig.params.len(),
                    chunk: super::Chunk::new(),
                    is_method: true,
                    is_constructor: false,
                    local_count: 0,
                    param_types,
                });
                self.classes[class_idx as usize]
                    .methods
                    .entry(sig.name.clone())
                    .or_default()
                    .push(fn_idx);
                self.compile_method_body(fn_idx as usize, &sig.params, body)?;
            }
        }

        self.current_class = saved_class;
        Ok(())
    }

    pub(super) fn compile_method_body(
        &mut self,
        fn_idx: usize,
        params: &[ast::Param],
        body: &ast::Block,
    ) -> Result<(), String> {
        let saved_function = self.current_function;
        let saved_locals = std::mem::take(&mut self.locals);
        let saved_local_count = self.local_count;
        let saved_scope_depth = self.scope_depth;
        let saved_handler_depth = self.handler_depth;

        self.current_function = fn_idx;
        self.locals.clear();
        self.local_count = 0;
        self.scope_depth = 0;
        self.handler_depth = 0;

        self.begin_scope();

        // Slot 0 = "this"
        self.declare_local("this")?;

        // Parameters start at slot 1.  Skip a leading "self" parameter —
        // it is a Rust-style receiver that aliases `this` (slot 0) and
        // is not passed by the caller (see register_class arity adjustment).
        for param in params {
            if param.name == "self" {
                continue;
            }
            self.declare_local(&param.name)?;
        }

        self.compile_block(body)?;

        // Ensure every method ends with RET.
        self.emit_opcode(OpCode::PUSH_VOID, 0);
        self.emit_opcode(OpCode::RET, 0);

        self.end_scope();

        // Store the number of local slots needed by this method.
        self.functions[fn_idx].local_count = self.local_count;

        self.current_function = saved_function;
        self.locals = saved_locals;
        self.local_count = saved_local_count;
        self.scope_depth = saved_scope_depth;
        self.handler_depth = saved_handler_depth;

        Ok(())
    }

    // -----------------------------------------------------------------------
    // Statement compilation
    // -----------------------------------------------------------------------

    pub(super) fn compile_block(&mut self, block: &ast::Block) -> Result<(), String> {
        for stmt in block {
            self.compile_stmt(stmt)?;
        }
        Ok(())
    }

    pub(super) fn compile_stmt(&mut self, stmt: &ast::Stmt) -> Result<(), String> {
        match stmt {
            ast::Stmt::VarDecl(var_decl) => {
                self.compile_var_decl(var_decl)?;
            }
            ast::Stmt::ConstDecl(const_decl) => {
                self.compile_var_decl(const_decl)?;
            }
            ast::Stmt::Expr(expr) => {
                self.compile_expr(expr)?;
                // Expression statements: the result stays on the stack.
                // Pop it unless it's void (the VM may optimise this).
                self.emit_opcode(OpCode::POP, 0);
            }
            ast::Stmt::If(if_stmt) => {
                self.compile_if(if_stmt)?;
            }
            ast::Stmt::While(while_stmt) => {
                self.compile_while(while_stmt)?;
            }
            ast::Stmt::DoWhile(do_while_stmt) => {
                self.compile_do_while(do_while_stmt)?;
            }
            ast::Stmt::WhileLet(while_let_stmt) => {
                self.compile_while_let(while_let_stmt)?;
            }
            ast::Stmt::For(for_stmt) => {
                self.compile_for(for_stmt)?;
            }
            ast::Stmt::CFor(cfor_stmt) => {
                self.compile_c_for(cfor_stmt)?;
            }
            ast::Stmt::Return(expr) => {
                // A call that is the entire return value can reuse this frame.
                // Exclude cleanup scopes and try blocks: TAIL_CALL replaces the
                // frame, so work emitted after it (handlers, cleanup) is dead.
                //
                // Async model: an async fn runs eagerly and its return value is
                // NOT wrapped in a Future, so a return is lowered exactly like a
                // plain fn's. `return await f` is never a tail candidate (the
                // value is an Await, not a Call), which is what we want: the
                // await must run in this frame so a propagated Result error or a
                // thrown future error unwinds through this function's handlers.
                let tail_candidate = matches!(expr, Some(ast::Expr::Call(_, _, _, _)))
                    && self.cleanup_scope_depth == 0
                    && self.handler_depth == 0;
                if tail_candidate {
                    self.tail_call = true;
                }
                if let Some(value) = expr {
                    self.compile_expr(value)?;
                } else {
                    self.emit_opcode(OpCode::PUSH_VOID, 0);
                }
                self.tail_call = false;
                // Unregister any enclosing try handlers: RET would otherwise
                // leave them on the handler stack, so a later unrelated
                // throw would unwind to a stale frame and corrupt the VM.
                for _ in 0..self.handler_depth {
                    self.emit_opcode(OpCode::POP_HANDLER, 0);
                }
                self.emit_opcode(OpCode::RET, 0);
            }
            ast::Stmt::Break => {
                self.compile_break(0)?;
            }
            ast::Stmt::Continue => {
                self.compile_continue(0)?;
            }
            ast::Stmt::Switch(switch_stmt) => {
                self.compile_switch(switch_stmt)?;
            }
            ast::Stmt::With(with_stmt) => {
                self.compile_with(with_stmt)?;
            }
            ast::Stmt::Block(block) => {
                self.begin_scope();
                self.compile_block(block)?;
                self.end_scope();
            }
            ast::Stmt::TupleDestructure { names, expr, mutable: _, span } => {
                self.compile_tuple_destructure(names, expr, span.line)?;
            }
            ast::Stmt::Throw(expr, span) => {
                // Compile the expression, then emit THROW to raise it as an
                // exception.  The VM unwinds to the nearest handler (if any)
                // or terminates with an error.
                self.compile_expr(expr)?;
                self.emit_opcode(OpCode::THROW, span.line);
            }
            ast::Stmt::TryCatch { try_block, catch_var, catch_var_type: _, catch_block, span: _ } => {
                // Layout:
                //   PUSH_HANDLER <catch_ip>   ; register exception handler
                //   <try_block>
                //   POP_HANDLER               ; try succeeded — unregister handler
                //   JMP <end>
                // catch_ip:
                //   STORE_LOCAL <slot>        ; bind thrown value to catch_var
                //   <catch_block>
                // end:
                let line = 0;

                // PUSH_HANDLER with placeholder catch IP (patched later).
                self.emit_opcode(OpCode::PUSH_HANDLER, line);
                let handler_ip_placeholder = self.current_ip();
                self.emit_u32(0, line); // placeholder for catch IP
                self.handler_depth += 1;

                // Compile the try block.
                self.compile_block(try_block)?;

                // Try succeeded — pop the handler and jump past the catch block.
                self.emit_opcode(OpCode::POP_HANDLER, line);
                self.handler_depth -= 1;
                self.emit_opcode(OpCode::JMP, line);
                let end_jump_offset = self.current_ip();
                self.emit_i32(0, line); // placeholder for end jump

                // Catch block entry point.
                let catch_ip = self.current_ip();
                // Patch the PUSH_HANDLER operand to point here.
                self.patch_u32_at(handler_ip_placeholder, catch_ip as u32);

                // Bind the thrown value (on top of stack) to catch_var.
                let slot = self.declare_local(catch_var)?;
                self.emit_opcode(OpCode::STORE_LOCAL, line);
                self.emit_u8(slot, line);

                // Compile the catch block.
                self.compile_block(catch_block)?;

                // Patch the JMP to land here (past the catch block).
                let end_ip = self.current_ip();
                let end_instr_end = end_jump_offset + 4;
                let offset = (end_ip - end_instr_end) as i32;
                self.patch_i32_at(end_jump_offset, offset);
            }
        }
        Ok(())
    }

    pub(super) fn compile_var_decl(&mut self, var_decl: &ast::VarDecl) -> Result<(), String> {
        let line = var_decl.span.line;
        // If this is a registered global, use STORE_GLOBAL.
        if let Some(global_idx) = self.lookup_global(&var_decl.name) {
            if let Some(ref init) = var_decl.init {
                self.compile_expr(init)?;
            } else {
                self.emit_opcode(OpCode::PUSH_NULL, line);
            }
            self.emit_opcode(OpCode::STORE_GLOBAL, line);
            self.emit_u16(global_idx, line);
            return Ok(());
        }
        if let Some(ref init) = var_decl.init {
            self.compile_expr(init)?;
            // If the variable has a declared type, cast the initializer to that type
            // so the stack value matches the declared type for correct opcode selection.
            // Skip the cast when there is no initializer (variable declared but not
            // yet assigned) – casting null to a primitive type would fail at runtime.
            if let Some(ref typ) = var_decl.typ {
                // A reference is a Value::Ref at runtime, not its pointee; casting
                // it to the inner primitive type would fail (and erase the ref).
                let is_ref = matches!(typ, ast::Type::Ref(_) | ast::Type::MutRef(_));
                let inferred = self.type_to_inferred(typ);
                if !is_ref && inferred != super::InferredType::Unknown && inferred != super::InferredType::String && inferred != super::InferredType::Bool && inferred != super::InferredType::Char && inferred != super::InferredType::Null && inferred != super::InferredType::Void && inferred != super::InferredType::Class {
                    let cast_target = self.type_to_cast_target(typ);
                    self.emit_opcode(OpCode::CAST, line);
                    self.emit_u8(cast_target as u8, line);
                }
            }
        } else {
            self.emit_opcode(OpCode::PUSH_NULL, line);
        }
        let local_type = var_decl.typ.as_ref().map_or(super::InferredType::Unknown, |t| self.type_to_inferred(t));
        let slot = self.declare_local_typed(&var_decl.name, local_type)?;
        self.emit_opcode(OpCode::STORE_LOCAL, line);
        self.emit_u8(slot, line);
        Ok(())
    }

    pub(super) fn compile_tuple_destructure(&mut self, names: &[String], expr: &ast::Expr, line: u32) -> Result<(), String> {
        // Pre-allocate slots for ALL names BEFORE compiling the expression.
        // The VM pre-allocates `local_count` slots at function entry and the
        // working stack starts at `base + local_count`. If we declare locals
        // after pushing the tuple onto the working stack, the new slots would
        // overlap with the working-stack position of the tuple, causing
        // STORE_LOCAL to overwrite the tuple. Declaring first ensures
        // local_count is correct so the working stack starts past all locals.
        let slots: Vec<u8> = names.iter()
            .map(|name| self.declare_local(name))
            .collect::<Result<Vec<u8>, String>>()?;
        // Compile the tuple expression (now pushed onto the working stack,
        // which starts past all pre-allocated locals).
        self.compile_expr(expr)?;
        // For each name, duplicate the tuple, get element at index, store to local
        for (i, slot) in slots.iter().enumerate() {
            self.emit_opcode(OpCode::DUP, line);
            self.emit_opcode(OpCode::TUPLE_GET, line);
            self.emit_u8(i as u8, line);
            self.emit_opcode(OpCode::STORE_LOCAL, line);
            self.emit_u8(*slot, line);
        }
        // Pop the remaining tuple from the stack
        self.emit_opcode(OpCode::POP, line);
        Ok(())
    }

    pub(super) fn compile_if(&mut self, if_stmt: &ast::IfStmt) -> Result<(), String> {
        let line = if_stmt.span.line;
        // compile condition
        self.compile_expr(&if_stmt.condition)?;
        self.emit_opcode(OpCode::JMP_IF_FALSE, line);
        let else_jump_offset = self.current_ip();
        self.emit_i32(0, line); // placeholder

        // compile then_branch
        self.compile_block(&if_stmt.then_branch)?;

        if let Some(ref else_branch) = if_stmt.else_branch {
            // Jump over else branch after then.
            self.emit_opcode(OpCode::JMP, line);
            let end_jump_offset = self.current_ip();
            self.emit_i32(0, line); // placeholder

            // Patch else jump to land here.
            let else_start = self.current_ip();
            let then_instr_end = else_jump_offset + 4; // past the i32 operand
            let offset = (else_start - then_instr_end) as i32;
            self.patch_i32_at(else_jump_offset, offset);

            // compile else_branch
            self.compile_block(else_branch)?;

            // Patch end jump.
            let end_ip = self.current_ip();
            let end_instr_end = end_jump_offset + 4;
            let offset = (end_ip - end_instr_end) as i32;
            self.patch_i32_at(end_jump_offset, offset);
        } else {
            // No else branch: patch the JMP_IF_FALSE to jump to end.
            let end_ip = self.current_ip();
            let then_instr_end = else_jump_offset + 4;
            let offset = (end_ip - then_instr_end) as i32;
            self.patch_i32_at(else_jump_offset, offset);
        }

        Ok(())
    }

    pub(super) fn compile_while(&mut self, while_stmt: &ast::WhileStmt) -> Result<(), String> {
        let line = while_stmt.span.line;
        let loop_start = self.current_ip();

        self.loop_stack.push(super::LoopInfo {
            continue_ip: loop_start,
            break_patches: Vec::new(),
            continue_patches: Vec::new(),
        });

        // compile condition
        self.compile_expr(&while_stmt.condition)?;
        self.emit_opcode(OpCode::JMP_IF_FALSE, line);
        let exit_jump_offset = self.current_ip();
        self.emit_i32(0, line); // placeholder

        // compile body
        self.compile_block(&while_stmt.body)?;

        // Jump back to loop start.
        self.emit_opcode(OpCode::JMP, line);
        let current = self.current_ip() + 4; // after the i32 operand
        let offset = (loop_start as isize - current as isize) as i32;
        self.emit_i32(offset, line);

        // Patch the exit jump.
        let end_ip = self.current_ip();
        let exit_instr_end = exit_jump_offset + 4;
        let offset = (end_ip - exit_instr_end) as i32;
        self.patch_i32_at(exit_jump_offset, offset);

        // Patch all break jumps.
        let loop_info = self.loop_stack.pop().unwrap();
        for (patch_offset, _line) in &loop_info.break_patches {
            let patch_instr_end = *patch_offset + 4;
            let offset = (end_ip - patch_instr_end) as i32;
            self.patch_i32_at(*patch_offset, offset);
        }

        Ok(())
    }

    pub(super) fn compile_do_while(&mut self, do_while_stmt: &ast::DoWhileStmt) -> Result<(), String> {
        let line = do_while_stmt.span.line;
        let loop_start = self.current_ip();

        // Push with continue_ip = CONTINUE_PENDING; continue statements in
        // the body will record patch locations instead of jumping to an
        // incorrect target. After body compilation we patch them to point
        // to the condition check.
        self.loop_stack.push(super::LoopInfo {
            continue_ip: super::CONTINUE_PENDING,
            break_patches: Vec::new(),
            continue_patches: Vec::new(),
        });

        // Compile body first (guaranteed first execution)
        self.compile_block(&do_while_stmt.body)?;

        // Now we know where the condition check begins — patch all continue
        // instructions to jump here instead of back to the body start.
        let condition_ip = self.current_ip();
        let continue_patches: Vec<(usize, u32)> = self.loop_stack.last().unwrap().continue_patches.clone();
        for (patch_offset, _line) in &continue_patches {
            let patch_instr_end = *patch_offset + 4;
            let offset = (condition_ip as isize - patch_instr_end as isize) as i32;
            self.patch_i32_at(*patch_offset, offset);
        }

        // Then compile condition
        self.compile_expr(&do_while_stmt.condition)?;

        // If condition is true, jump back to body start
        self.emit_opcode(OpCode::JMP_IF_TRUE, line);
        let current = self.current_ip() + 4; // after the i32 operand
        let offset = (loop_start as isize - current as isize) as i32;
        self.emit_i32(offset, line);

        // Patch all break jumps.
        let end_ip = self.current_ip();
        let loop_info = self.loop_stack.pop().unwrap();
        for (patch_offset, _line) in &loop_info.break_patches {
            let patch_instr_end = *patch_offset + 4;
            let offset = (end_ip - patch_instr_end) as i32;
            self.patch_i32_at(*patch_offset, offset);
        }

        Ok(())
    }


    pub(super) fn compile_break(&mut self, line: u32) -> Result<(), String> {
        if self.loop_stack.is_empty() {
            return Err("'break' outside of loop".to_string());
        }
        self.emit_opcode(OpCode::JMP, line);
        let patch_offset = self.current_ip();
        self.emit_i32(0, line); // placeholder
        self.loop_stack
            .last_mut()
            .unwrap()
            .break_patches
            .push((patch_offset, line));
        Ok(())
    }

    pub(super) fn compile_continue(&mut self, line: u32) -> Result<(), String> {
        if self.loop_stack.is_empty() {
            return Err("'continue' outside of loop".to_string());
        }
        self.emit_opcode(OpCode::JMP, line);
        let patch_offset = self.current_ip();
        // Snapshot continue_ip to avoid dual borrow with loop_stack mutation.
        let saved_ip = self.loop_stack.last().map(|li| li.continue_ip).unwrap_or(0);
        if saved_ip == super::CONTINUE_PENDING {
            // Use index-based access that doesn't conflict with the snapshot.
            let idx = self.loop_stack.len() - 1;
            self.loop_stack[idx].continue_patches.push((patch_offset, line));
            self.emit_i32(0, line);
        } else {
            let current = patch_offset + 4;
            let offset = (saved_ip as isize - current as isize) as i32;
            self.emit_i32(offset, line);
        }
        Ok(())
    }

    pub(super) fn compile_switch(&mut self, switch_stmt: &ast::SwitchStmt) -> Result<(), String> {
        let line = switch_stmt.span.line;
        // Compile the subject expression.
        self.compile_expr(&switch_stmt.expr)?;

        let mut end_jumps: Vec<usize> = Vec::new();

        for case in &switch_stmt.cases {
            // DUP the subject for matching.
            self.emit_opcode(OpCode::DUP, line);

            // Compile the pattern match.
            self.compile_pattern_match(&case.pattern)?;

            // If pattern doesn't match, jump to next case.
            self.emit_opcode(OpCode::JMP_IF_FALSE, line);
            let next_case_offset = self.current_ip();
            self.emit_i32(0, line); // placeholder

            // Pattern matched: store extracted fields into local variables.
            if let ast::Pattern::Constructor { bindings, .. } = &case.pattern {
                if !bindings.is_empty() {
                    // Fields are on stack in order (first deepest, last on top).
                    // Store them in reverse order.
                    for binding in bindings.iter().rev() {
                        if binding != "_" {
                            let slot = self.declare_local(binding)?;
                            self.emit_opcode(OpCode::STORE_LOCAL, line);
                            self.emit_u8(slot, line);
                        } else {
                            // Wildcard: just pop the field.
                            self.emit_opcode(OpCode::POP, line);
                        }
                    }
                }
            }

            // POP the subject.
            self.emit_opcode(OpCode::POP, line);

            // Compile case body.
            self.compile_block(&case.body)?;

            // Jump to end of switch (so we don't fall through).
            self.emit_opcode(OpCode::JMP, line);
            let end_jump_offset = self.current_ip();
            self.emit_i32(0, line); // placeholder
            end_jumps.push(end_jump_offset);

            // Patch the next-case jump to land here.
            let next_ip = self.current_ip();
            let next_instr_end = next_case_offset + 4;
            let offset = (next_ip - next_instr_end) as i32;
            self.patch_i32_at(next_case_offset, offset);
        }

        // Default case (if any).
        if let Some(ref default_body) = switch_stmt.default {
            // POP the subject (no case matched).
            self.emit_opcode(OpCode::POP, line);
            self.compile_block(default_body)?;
        } else {
            // No default: just pop the subject.
            self.emit_opcode(OpCode::POP, line);
        }

        // Patch all end jumps.
        let end_ip = self.current_ip();
        for offset in &end_jumps {
            let instr_end = *offset + 4;
            let jump = (end_ip - instr_end) as i32;
            self.patch_i32_at(*offset, jump);
        }

        Ok(())
    }

    pub(super) fn compile_with(&mut self, with_stmt: &ast::WithStmt) -> Result<(), String> {
        let line = with_stmt.span.line;

        // Compile the resource expression — result on stack.
        self.compile_expr(&with_stmt.resource_expr)?;

        // Begin a new scope for the with-statement.
        self.begin_scope();

        // Store the resource into a local variable.
        let var_name = match &with_stmt.var_name {
            Some(name) => name.clone(),
            None => "__with_resource".to_string(),
        };
        let resource_slot = self.declare_local(&var_name)?;
        self.emit_opcode(OpCode::STORE_LOCAL, line);
        self.emit_u8(resource_slot, line);

        // Compile the body. A `return` inside must not reuse the frame:
        // the .close() call below is cleanup that TAIL_CALL would skip.
        self.cleanup_scope_depth += 1;
        self.compile_block(&with_stmt.body)?;
        self.cleanup_scope_depth -= 1;

        // After the body completes normally, call .close() on the resource.
        // Load the resource, invoke close(), pop the result.
        self.emit_opcode(OpCode::LOAD_LOCAL, line);
        self.emit_u8(resource_slot, line);
        let close_idx = self.intern_string("close");
        self.emit_opcode(OpCode::INVOKE_VIRTUAL, line);
        self.emit_u16(close_idx, line);
        self.emit_u8(0, line); // 0 args
        self.emit_opcode(OpCode::POP, line); // discard close() return

        self.end_scope();

        Ok(())
    }

    pub(super) fn compile_pattern_match(&mut self, pattern: &ast::Pattern) -> Result<(), String> {
        match pattern {
            ast::Pattern::Literal(lit) => {
                // Compile the literal, then emit equality comparison.
                self.compile_literal(lit, 0)?;
                let ty = self.infer_literal_type(lit);
                self.emit_eq_opcode(ty, 0);
            }
            ast::Pattern::Wildcard => {
                // Always matches. Replace the DUP'd subject with true.
                self.emit_opcode(OpCode::POP, 0);
                self.emit_opcode(OpCode::PUSH_BOOL, 0);
                self.emit_u8(1, 0);
            }
            ast::Pattern::Constructor { name, bindings } => {
                // Check if this is an enum variant.
                if let Some((_enum_name, _variant_idx)) = self.variant_map.get(name) {
                    // MATCH_ENUM: u16 variant name index + i32 jump offset
                    let variant_idx = self.intern_string(name);
                    self.emit_opcode(OpCode::MATCH_ENUM, 0);
                    self.emit_u16(variant_idx, 0);
                    // The jump offset for MATCH_ENUM is handled by the VM at runtime.
                    // We emit 0 as placeholder; the VM reads the variant name and decides.
                    self.emit_i32(0, 0);
                } else if name == "Ok" {
                    self.emit_opcode(OpCode::MATCH_OK, 0);
                    self.emit_i32(0, 0);
                } else if name == "Err" {
                    self.emit_opcode(OpCode::MATCH_ERR, 0);
                    self.emit_i32(0, 0);
                } else {
                    return Err(format!("Unknown pattern constructor '{}'", name));
                }

                // If there are bindings, we don't need to do anything extra here;
                // the VM will extract the fields after a successful match.
                let _ = bindings;
            }
        }
        Ok(())
    }
}
