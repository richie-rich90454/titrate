use super::*;

// ---------------------------------------------------------------------------
// Variable declarations
// ---------------------------------------------------------------------------

impl Parser {
    /// Parse `let x: type = expr;` or `let x = expr;`
    pub(super) fn parse_let_decl(&mut self, mutable: bool) -> Result<ast::VarDecl, String> {
        let span = self.make_span();
        let name_tok = self.advance();
        let name = token_as_name(&name_tok)
            .ok_or_else(|| format!("Expected variable name, found {}", name_tok))?;

        let typ = if self.match_token(&lexer::Token::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };

        let init = if self.match_token(&lexer::Token::Equals) {
            Some(self.parse_expression()?)
        } else {
            None
        };

        self.expect(&lexer::Token::Semicolon)?;
        Ok(ast::VarDecl {
            name,
            typ,
            init,
            mutable,
            span,
        })
    }

    /// Parse `var x = expr;` — desugar to let with mutable=true
    pub(super) fn parse_var_decl(&mut self) -> Result<ast::VarDecl, String> {
        let span = self.make_span();
        let name_tok = self.advance();
        let name = token_as_name(&name_tok)
            .ok_or_else(|| format!("Expected variable name, found {}", name_tok))?;

        let typ = if self.match_token(&lexer::Token::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };

        let init = if self.match_token(&lexer::Token::Equals) {
            Some(self.parse_expression()?)
        } else {
            None
        };

        self.expect(&lexer::Token::Semicolon)?;
        Ok(ast::VarDecl {
            name,
            typ,
            init,
            mutable: true,
            span,
        })
    }

    /// Parse `const X: type = expr;`
    pub(super) fn parse_const_decl(&mut self) -> Result<ast::VarDecl, String> {
        let span = self.make_span();
        let name_tok = self.advance();
        let name = token_as_name(&name_tok)
            .ok_or_else(|| format!("Expected constant name, found {}", name_tok))?;

        let typ = if self.match_token(&lexer::Token::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };

        self.expect(&lexer::Token::Equals)?;
        let init = self.parse_expression()?;
        self.expect(&lexer::Token::Semicolon)?;
        Ok(ast::VarDecl {
            name,
            typ,
            init: Some(init),
            mutable: false,
            span,
        })
    }

    /// Parse tuple destructuring: `let (a, b, ...) = expr;` or `var (a, b, ...) = expr;`
    /// Also supports optional type annotations: `let (a: Type, b: Type) = expr;`
    /// and overall type: `let (a, b): Type = expr;`
    pub(super) fn parse_tuple_destructure(&mut self, mutable: bool) -> Result<ast::Stmt, String> {
        let span = self.make_span();
        self.expect(&lexer::Token::LeftParen)?;
        let mut names = Vec::new();
        loop {
            let name_tok = self.advance();
            let name = token_as_name(&name_tok)
                .ok_or_else(|| format!("Expected identifier in tuple destructuring, found {}", name_tok))?;
            names.push(name);
            // Skip optional per-element type annotation: `name: Type`
            if self.match_token(&lexer::Token::Colon) {
                let _ = self.parse_type()?;
            }
            if !self.match_token(&lexer::Token::Comma) {
                break;
            }
        }
        self.expect(&lexer::Token::RightParen)?;
        // Skip optional overall type annotation: `(a, b): Type`
        if self.match_token(&lexer::Token::Colon) {
            let _ = self.parse_type()?;
        }
        self.expect(&lexer::Token::Equals)?;
        let expr = self.parse_expression()?;
        self.expect(&lexer::Token::Semicolon)?;
        Ok(ast::Stmt::TupleDestructure { names, expr, mutable, span })
    }
}

// ---------------------------------------------------------------------------
// Statements
// ---------------------------------------------------------------------------

impl Parser {
    pub(super) fn parse_stmt(&mut self) -> Result<ast::Stmt, String> {
        self.enter_recursion()?;
        let result = self.parse_stmt_inner();
        self.leave_recursion();
        result
    }

    fn parse_stmt_inner(&mut self) -> Result<ast::Stmt, String> {
        match self.peek().clone() {
            lexer::Token::LeftBrace => {
                let block = self.parse_block()?;
                Ok(ast::Stmt::Block(block))
            }
            lexer::Token::If => {
                self.advance();
                self.parse_if_stmt()
            }
            lexer::Token::Do => {
                self.advance();
                self.parse_do_while_stmt()
            }
            lexer::Token::While => {
                self.advance();
                self.parse_while_stmt()
            }
            lexer::Token::For => {
                self.advance();
                self.parse_for_stmt()
            }
            lexer::Token::Return => {
                self.advance();
                self.parse_return_stmt()
            }
            lexer::Token::Break => {
                self.advance();
                self.expect(&lexer::Token::Semicolon)?;
                Ok(ast::Stmt::Break)
            }
            lexer::Token::Continue => {
                self.advance();
                self.expect(&lexer::Token::Semicolon)?;
                Ok(ast::Stmt::Continue)
            }
            lexer::Token::Switch => {
                self.advance();
                self.parse_switch_stmt()
            }
            lexer::Token::With => {
                self.advance();
                self.parse_with_stmt()
            }
            lexer::Token::Throw => {
                self.advance();
                let span = self.make_span();
                let expr = self.parse_expression()?;
                self.expect(&lexer::Token::Semicolon)?;
                Ok(ast::Stmt::Throw(expr, span))
            }
            lexer::Token::Try => {
                self.advance();
                self.parse_try_catch_stmt()
            }
            lexer::Token::Let => {
                self.advance();
                // Check for tuple destructuring: let (a, b, ...) = expr;
                if self.is_at(&lexer::Token::LeftParen) {
                    self.parse_tuple_destructure(true)
                } else {
                    let vd = self.parse_let_decl(true)?;
                    Ok(ast::Stmt::VarDecl(vd))
                }
            }
            lexer::Token::Var => {
                self.advance();
                // Check for tuple destructuring: var (a, b, ...) = expr;
                if self.is_at(&lexer::Token::LeftParen) {
                    self.parse_tuple_destructure(true)
                } else {
                    let vd = self.parse_var_decl()?;
                    Ok(ast::Stmt::VarDecl(vd))
                }
            }
            lexer::Token::Const => {
                self.advance();
                // const let X = expr; — immutable with type inference
                if self.match_token(&lexer::Token::Let) {
                    let vd = self.parse_let_decl(false)?;
                    Ok(ast::Stmt::ConstDecl(vd))
                // const var X: type = expr; — immutable with explicit type
                } else if self.match_token(&lexer::Token::Var) {
                    let vd = self.parse_var_decl()?;
                    Ok(ast::Stmt::ConstDecl(ast::VarDecl {
                        mutable: false,
                        ..vd
                    }))
                } else {
                    let vd = self.parse_const_decl()?;
                    Ok(ast::Stmt::ConstDecl(vd))
                }
            }
            // unsafe { ... } as a statement — no semicolon needed
            lexer::Token::Unsafe => {
                self.advance();
                let span = self.make_span();
                let block = self.parse_block()?;
                Ok(ast::Stmt::Expr(ast::Expr::UnsafeBlock(block, span)))
            }
            // region name { ... } as a statement — no semicolon needed
            lexer::Token::Region => {
                self.advance();
                let span = self.make_span();
                let _name_tok = self.expect(&lexer::Token::Identifier(String::new()))?;
                let block = self.parse_block()?;
                Ok(ast::Stmt::Expr(ast::Expr::RegionBlock(block, span)))
            }
            // Type name = expr; → desugar to let with type and mutable=true
            // But if the type keyword is followed by something that isn't a name
            // (e.g. `size = this.pos;` where `size` is a variable), treat the
            // type keyword as a variable name and parse as an expression statement.
            tok if is_type_keyword(&tok) => {
                let next_is_name = self.tokens.get(self.pos + 1)
                    .map(|st| token_as_name(&st.token).is_some())
                    .unwrap_or(false);
                if next_is_name {
                    let span = self.make_span();
                    let type_tok = self.advance();
                    let type_name = type_keyword_name(&type_tok)
                        .ok_or_else(|| format!("Expected type keyword, found {}", type_tok))?;
                    let typ = ast::Type::simple(&type_name);

                    let name_tok = self.advance();
                    let name = token_as_name(&name_tok)
                        .ok_or_else(|| format!("Expected variable name, found {}", name_tok))?;

                    let init = if self.match_token(&lexer::Token::Equals) {
                        Some(self.parse_expression()?)
                    } else {
                        None
                    };
                    self.expect(&lexer::Token::Semicolon)?;
                    Ok(ast::Stmt::VarDecl(ast::VarDecl {
                        name,
                        typ: Some(typ),
                        init,
                        mutable: true,
                        span,
                    }))
                } else {
                    // Type keyword used as a variable name (e.g. `size = x;`)
                    let expr = self.parse_expression()?;
                    self.expect(&lexer::Token::Semicolon)?;
                    Ok(ast::Stmt::Expr(expr))
                }
            }
            _ => {
                // Expression statement
                let expr = self.parse_expression()?;
                self.expect(&lexer::Token::Semicolon)?;
                Ok(ast::Stmt::Expr(expr))
            }
        }
    }

    pub(super) fn parse_block(&mut self) -> Result<ast::Block, String> {
        self.expect(&lexer::Token::LeftBrace)?;
        let mut stmts = Vec::new();
        while !self.is_at(&lexer::Token::RightBrace) && !self.is_eof() {
            stmts.push(self.parse_stmt()?);
        }
        self.expect(&lexer::Token::RightBrace)?;
        Ok(stmts)
    }

    pub(super) fn parse_if_stmt(&mut self) -> Result<ast::Stmt, String> {
        let span = self.make_span();
        // Condition may or may not be in parens
        let condition = if self.match_token(&lexer::Token::LeftParen) {
            let expr = self.parse_expression()?;
            self.expect(&lexer::Token::RightParen)?;
            expr
        } else {
            self.parse_expression()?
        };

        let then_branch = self.parse_block()?;

        let else_branch = if self.match_token(&lexer::Token::Else) {
            if self.is_at(&lexer::Token::If) {
                // else if — this recursion does not go through parse_stmt, so
                // the depth guard must be applied explicitly.
                self.enter_recursion()?;
                self.advance();
                let result = self.parse_if_stmt();
                self.leave_recursion();
                Some(vec![result?])
            } else {
                Some(self.parse_block()?)
            }
        } else {
            None
        };

        Ok(ast::Stmt::If(ast::IfStmt {
            condition,
            then_branch,
            else_branch,
            span,
        }))
    }

    pub(super) fn parse_while_stmt(&mut self) -> Result<ast::Stmt, String> {
        let span = self.make_span();

        // Check for while-let: while let name = expr { body }
        if self.is_at(&lexer::Token::Let) {
            self.advance(); // consume 'let'
            let name_tok = self.expect(&lexer::Token::Identifier(String::new()))?;
            let var_name = match name_tok {
                lexer::Token::Identifier(s) => s,
                _ => return Err(self.err(format!("Expected identifier after 'while let', found {}", name_tok))),
            };
            self.expect(&lexer::Token::Equals)?;
            let expr = if self.match_token(&lexer::Token::LeftParen) {
                let e = self.parse_expression()?;
                self.expect(&lexer::Token::RightParen)?;
                e
            } else {
                self.parse_expression()?
            };
            let body = self.parse_block()?;
            return Ok(ast::Stmt::WhileLet(ast::WhileLetStmt {
                var_name,
                expr,
                body,
                span,
            }));
        }

        let condition = if self.match_token(&lexer::Token::LeftParen) {
            let expr = self.parse_expression()?;
            self.expect(&lexer::Token::RightParen)?;
            expr
        } else {
            self.parse_expression()?
        };

        let body = self.parse_block()?;
        Ok(ast::Stmt::While(ast::WhileStmt { condition, body, span }))
    }

    pub(super) fn parse_do_while_stmt(&mut self) -> Result<ast::Stmt, String> {
        let span = self.make_span();

        // Parse body: do { ... }
        let body = self.parse_block()?;

        // Expect 'while'
        let while_tok = self.expect(&lexer::Token::While)?;
        if !matches!(while_tok, lexer::Token::While) {
            return Err(self.err(format!("Expected 'while' after do block, found {}", while_tok)));
        }

        // Parse condition: while (expr)
        let condition = if self.match_token(&lexer::Token::LeftParen) {
            let expr = self.parse_expression()?;
            self.expect(&lexer::Token::RightParen)?;
            expr
        } else {
            self.parse_expression()?
        };

        // Optional trailing semicolon
        let _ = self.match_token(&lexer::Token::Semicolon);

        Ok(ast::Stmt::DoWhile(ast::DoWhileStmt { body, condition, span }))
    }

    pub(super) fn parse_for_stmt(&mut self) -> Result<ast::Stmt, String> {
        let span = self.make_span();
        let has_parens = self.match_token(&lexer::Token::LeftParen);

        if has_parens && self.is_c_style_for() {
            return self.parse_c_for_stmt(span);
        }

        // for-in loop: for ([var] name in expr) { body }  or  for [var] name in expr { body }
        let _var_kw = self.match_token(&lexer::Token::Var); // optional 'var'
        let name_tok = self.expect(&lexer::Token::Identifier(String::new()))?;
        let var = match name_tok {
            lexer::Token::Identifier(s) => s,
            _ => return Err(self.err(format!("Expected loop variable, found {}", name_tok))),
        };
        // Expect 'in' as an identifier
        let in_tok = self.expect(&lexer::Token::Identifier(String::new()))?;
        match &in_tok {
            lexer::Token::Identifier(s) if s == "in" => {}
            _ => return Err(self.err(format!("Expected 'in' in for loop, found {}", in_tok))),
        }
        let iterable = self.parse_expression()?;
        if has_parens {
            self.expect(&lexer::Token::RightParen)?;
        }
        let body = self.parse_block()?;
        Ok(ast::Stmt::For(ast::ForStmt {
            var,
            iterable,
            body,
            span,
        }))
    }

    /// Lookahead to determine if a `for (` is a C-style for loop.
    /// C-style: `for (let j = ...; ...)` or `for (var j = ...; ...)` or `for (expr; ...)`
    /// For-in: `for (name in ...)` or `for (var name in ...)`
    pub(super) fn is_c_style_for(&self) -> bool {
        let mut pos = self.pos;

        // Check for `let` or `var` after `(`
        if let Some(st) = self.tokens.get(pos) {
            if matches!(st.token, lexer::Token::Let | lexer::Token::Var) {
                pos += 1;
                // After let/var, check if next is Identifier followed by `=` (C-style) or `in` (for-in)
                if let Some(st2) = self.tokens.get(pos) {
                    if let lexer::Token::Identifier(_) = &st2.token {
                        pos += 1;
                        if let Some(st3) = self.tokens.get(pos) {
                            // `=` means C-style, `in` means for-in
                            return matches!(st3.token, lexer::Token::Equals);
                        }
                    }
                }
                // If we can't determine, assume not C-style
                return false;
            }
        }

        // Otherwise, check if the tokens before the first `;` look like an expression
        // (not `identifier in`). We scan for a semicolon at the same nesting level.
        let mut depth = 0;
        let mut found_semi = false;
        let mut found_in = false;
        let mut scan_pos = pos;
        while let Some(st) = self.tokens.get(scan_pos) {
            match &st.token {
                lexer::Token::LeftParen | lexer::Token::LeftBracket | lexer::Token::LeftBrace => {
                    depth += 1;
                }
                lexer::Token::RightParen | lexer::Token::RightBracket | lexer::Token::RightBrace => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                lexer::Token::Semicolon if depth == 0 => {
                    found_semi = true;
                    break;
                }
                lexer::Token::Identifier(ref s) if s == "in" && depth == 0 => {
                    // Check if this `in` is preceded by an identifier (for-in pattern)
                    // and followed by an expression (not a semicolon)
                    found_in = true;
                    break;
                }
                _ => {}
            }
            scan_pos += 1;
        }

        found_semi && !found_in
    }

    /// Parse a C-style for loop: `for (init; cond; incr) { body }`
    pub(super) fn parse_c_for_stmt(&mut self, span: ast::Span) -> Result<ast::Stmt, String> {
        // We've already consumed `for (`
        // Parse init
        let init = if self.is_at(&lexer::Token::Semicolon) {
            self.advance(); // consume `;`
            None
        } else if self.is_at(&lexer::Token::Let) {
            self.advance();
            let vd = self.parse_let_decl(true)?;
            Some(Box::new(ast::Stmt::VarDecl(vd)))
        } else if self.is_at(&lexer::Token::Var) {
            self.advance();
            let vd = self.parse_var_decl()?;
            Some(Box::new(ast::Stmt::VarDecl(vd)))
        } else {
            // Expression statement (without semicolon consumed by parse_stmt)
            let expr = self.parse_expression()?;
            self.expect(&lexer::Token::Semicolon)?;
            Some(Box::new(ast::Stmt::Expr(expr)))
        };

        // Parse condition
        let condition = if self.is_at(&lexer::Token::Semicolon) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect(&lexer::Token::Semicolon)?;

        // Parse increment
        let increment = if self.is_at(&lexer::Token::RightParen) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect(&lexer::Token::RightParen)?;

        let body = self.parse_block()?;

        Ok(ast::Stmt::CFor(ast::CForStmt {
            init,
            condition,
            increment,
            body,
            span,
        }))
    }

    pub(super) fn parse_return_stmt(&mut self) -> Result<ast::Stmt, String> {
        if self.match_token(&lexer::Token::Semicolon) {
            Ok(ast::Stmt::Return(None))
        } else {
            let expr = self.parse_expression()?;
            self.expect(&lexer::Token::Semicolon)?;
            Ok(ast::Stmt::Return(Some(expr)))
        }
    }

    pub(super) fn parse_switch_stmt(&mut self) -> Result<ast::Stmt, String> {
        let span = self.make_span();
        let expr = self.parse_expression()?;
        self.expect(&lexer::Token::LeftBrace)?;

        let mut cases = Vec::new();
        let mut default = None;

        while !self.is_at(&lexer::Token::RightBrace) && !self.is_eof() {
            if self.match_token(&lexer::Token::Case) {
                let pattern = self.parse_pattern()?;
                self.expect(&lexer::Token::FatArrow)?;
                let body = self.parse_case_body()?;
                cases.push(ast::Case { pattern, body });
            } else if self.match_token(&lexer::Token::Default) {
                self.expect(&lexer::Token::FatArrow)?;
                let body = self.parse_case_body()?;
                default = Some(body);
            } else {
                return Err(self.err(format!("Expected 'case' or 'default' in switch, found {}", self.peek())));
            }
        }

        self.expect(&lexer::Token::RightBrace)?;
        Ok(ast::Stmt::Switch(ast::SwitchStmt {
            expr,
            cases,
            default,
            span,
        }))
    }

    /// Parse the body of a switch case — either a single statement or a block.
    pub(super) fn parse_case_body(&mut self) -> Result<ast::Block, String> {
        if self.is_at(&lexer::Token::LeftBrace) {
            self.parse_block()
        } else {
            let stmt = self.parse_stmt()?;
            Ok(vec![stmt])
        }
    }

    /// Parse a with-statement: `with (resource) { body }` or `with (let f: T = expr) { body }`
    pub(super) fn parse_with_stmt(&mut self) -> Result<ast::Stmt, String> {
        let span = self.make_span();
        self.expect(&lexer::Token::LeftParen)?;

        // Check for `let name [: Type] = expr` form
        let (resource_expr, var_name, var_type) = if self.match_token(&lexer::Token::Let) {
            let name_tok = self.expect(&lexer::Token::Identifier(String::new()))?;
            let name = match name_tok {
                lexer::Token::Identifier(s) => s,
                _ => return Err(self.err(format!("Expected identifier after 'with let', found {}", name_tok))),
            };
            let typ = if self.match_token(&lexer::Token::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(&lexer::Token::Equals)?;
            let expr = self.parse_expression()?;
            (expr, Some(name), typ)
        } else {
            // Simple form: with (expr) { body }
            let expr = self.parse_expression()?;
            (expr, None, None)
        };

        self.expect(&lexer::Token::RightParen)?;
        let body = self.parse_block()?;

        Ok(ast::Stmt::With(ast::WithStmt {
            resource_expr,
            var_name,
            var_type,
            body,
            span,
        }))
    }

    /// Parse `try { ... } catch (var: Type) { ... } [finally { ... }]`.
    ///
    /// `finally` has no dedicated AST node: it is desugared into ordinary
    /// `try`/`catch` plus a rewrite that runs the finally body before every
    /// exit (return, and break/continue that leave the protected blocks) and
    /// on the throw paths (see the `finally` desugaring section below). That
    /// keeps every backend (VM, LLVM, WASM, interpreter) consistent without a
    /// new AST variant.
    pub(super) fn parse_try_catch_stmt(&mut self) -> Result<ast::Stmt, String> {
        let span = self.make_span();
        let try_block = self.parse_block()?;

        // Check for catch clause
        let catch_clause = if self.match_token(&lexer::Token::Catch) {
            self.expect(&lexer::Token::LeftParen)?;
            let name_tok = self.expect(&lexer::Token::Identifier(String::new()))?;
            let catch_var = match name_tok {
                lexer::Token::Identifier(s) => s,
                _ => return Err(self.err(format!("Expected identifier in catch, found {}", name_tok))),
            };
            let catch_var_type = if self.match_token(&lexer::Token::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            self.expect(&lexer::Token::RightParen)?;
            let catch_block = self.parse_block()?;
            Some((catch_var, catch_var_type, catch_block))
        } else {
            None
        };

        // Check for optional finally
        let finally_block = if self.match_token(&lexer::Token::Finally) {
            Some(self.parse_block()?)
        } else {
            None
        };

        match (catch_clause, finally_block) {
            (Some((catch_var, catch_var_type, catch_block)), Some(finally_block)) => {
                Ok(desugar_try_catch_finally(
                    try_block,
                    catch_var,
                    catch_var_type,
                    catch_block,
                    finally_block,
                    span,
                ))
            }
            (Some((catch_var, catch_var_type, catch_block)), None) => Ok(ast::Stmt::TryCatch {
                try_block,
                catch_var,
                catch_var_type,
                catch_block,
                span,
            }),
            (None, Some(finally_block)) => Ok(desugar_try_finally(try_block, finally_block, span)),
            (None, None) => Err(self.err("Expected 'catch' or 'finally' after try block")),
        }
    }
}

// ---------------------------------------------------------------------------
// `finally` desugaring
// ---------------------------------------------------------------------------
//
// `finally` has no AST node: it is lowered at parse time so every backend
// shares one implementation. The protected blocks run `finally` on:
//   - normal completion,
//   - a caught error,
//   - `return` (the value is evaluated first, matching §11.6),
//   - `break` / `continue` that leave the protected blocks,
//   - an error thrown by the catch block (re-raised after `finally`).
//
// Known limits (documented in docs/reference/spec.md §25.12):
//   - a `break`/`continue` that targets a loop nested *inside* the protected
//     block does not leave it, so it does not run `finally`;
//   - a `finally` body that itself exits abnormally (return/throw/break) may
//     cause the body to run more than once;
//   - the finally body is textually duplicated at each exit, so it must not
//     reference variables that are out of scope on some of those paths.

/// Which enclosing constructs a `break`/`continue` would leave. A loop body
/// resets both (its `break`/`continue` target that loop); a switch body resets
/// only `break` (its `break` targets the switch, `continue` still targets the
/// enclosing loop).
#[derive(Clone, Copy)]
struct ExitScope {
    break_eligible: bool,
    continue_eligible: bool,
}

impl ExitScope {
    const PROTECTED: ExitScope = ExitScope {
        break_eligible: true,
        continue_eligible: true,
    };

    fn in_loop(self) -> ExitScope {
        ExitScope {
            break_eligible: false,
            continue_eligible: false,
        }
    }

    fn in_switch(self) -> ExitScope {
        ExitScope {
            break_eligible: false,
            continue_eligible: self.continue_eligible,
        }
    }
}

fn next_finally_id() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

/// Append `finally_block` after `block`, and inject it before every exit
/// (return/break/continue) reachable inside `block`.
fn with_finally(block: &ast::Block, finally_block: &ast::Block) -> ast::Block {
    let mut out = inject_finally_before_exits(block, finally_block, ExitScope::PROTECTED);
    out.extend(finally_block.iter().cloned());
    out
}

/// `try { .. } catch (v) { .. } finally { F }`
fn desugar_try_catch_finally(
    try_block: ast::Block,
    catch_var: String,
    catch_var_type: Option<ast::Type>,
    catch_block: ast::Block,
    finally_block: ast::Block,
    span: ast::Span,
) -> ast::Stmt {
    // The try body runs F on every exit and after normal completion.
    let try_block = with_finally(&try_block, &finally_block);

    // The catch body runs F before its exits; wrap it so a throw from the
    // catch body also runs F (then re-raises), and append F for normal exit.
    let err_var = format!("__finally_error_{}", next_finally_id());
    let catch_core =
        inject_finally_before_exits(&catch_block, &finally_block, ExitScope::PROTECTED);
    let mut catch_throw_cleanup = finally_block.clone();
    catch_throw_cleanup.push(ast::Stmt::Throw(
        ast::Expr::Identifier(err_var.clone(), ast::Span::unknown()),
        ast::Span::unknown(),
    ));
    let mut catch_block = vec![ast::Stmt::TryCatch {
        try_block: catch_core,
        catch_var: err_var,
        catch_var_type: None,
        catch_block: catch_throw_cleanup,
        span,
    }];
    catch_block.extend(finally_block.iter().cloned());

    ast::Stmt::TryCatch {
        try_block,
        catch_var,
        catch_var_type,
        catch_block,
        span,
    }
}

/// `try { .. } finally { F }` == `try { .. } catch (e) { F; throw e; }` with F
/// also on the normal path. The error is re-raised after F unless F itself
/// returns or throws.
fn desugar_try_finally(
    try_block: ast::Block,
    finally_block: ast::Block,
    span: ast::Span,
) -> ast::Stmt {
    let err_var = format!("__finally_error_{}", next_finally_id());
    let mut catch_block = finally_block.clone();
    catch_block.push(ast::Stmt::Throw(
        ast::Expr::Identifier(err_var.clone(), ast::Span::unknown()),
        ast::Span::unknown(),
    ));
    ast::Stmt::TryCatch {
        try_block: with_finally(&try_block, &finally_block),
        catch_var: err_var,
        catch_var_type: None,
        catch_block,
        span,
    }
}

fn inject_finally_before_exits(
    block: &ast::Block,
    finally_block: &ast::Block,
    scope: ExitScope,
) -> ast::Block {
    block
        .iter()
        .flat_map(|stmt| inject_finally_in_stmt(stmt, finally_block, scope))
        .collect()
}

fn inject_finally_in_optional_block(
    block: &Option<ast::Block>,
    finally_block: &ast::Block,
    scope: ExitScope,
) -> Option<ast::Block> {
    block
        .as_ref()
        .map(|b| inject_finally_before_exits(b, finally_block, scope))
}

/// Rewrite a single statement, recursively, so that every exit that leaves the
/// protected blocks first runs `finally_block`. A `return` value is evaluated
/// into a temporary before the finally body, matching §11.6 (`return e`
/// evaluates `e`, then runs pending finally blocks).
fn inject_finally_in_stmt(
    stmt: &ast::Stmt,
    finally_block: &ast::Block,
    scope: ExitScope,
) -> Vec<ast::Stmt> {
    use ast::Stmt as S;
    match stmt {
        S::Return(expr) => {
            let mut out = Vec::new();
            let ret_expr = match expr {
                Some(e) => {
                    let tmp = format!("__finally_return_value_{}", next_finally_id());
                    out.push(S::VarDecl(ast::VarDecl {
                        name: tmp.clone(),
                        typ: None,
                        init: Some(e.clone()),
                        mutable: false,
                        span: ast::Span::unknown(),
                    }));
                    Some(ast::Expr::Identifier(tmp, ast::Span::unknown()))
                }
                None => None,
            };
            out.extend(finally_block.iter().cloned());
            out.push(S::Return(ret_expr));
            out
        }
        S::Break if scope.break_eligible => {
            let mut out = finally_block.clone();
            out.push(S::Break);
            out
        }
        S::Continue if scope.continue_eligible => {
            let mut out = finally_block.clone();
            out.push(S::Continue);
            out
        }
        S::Block(b) => vec![S::Block(inject_finally_before_exits(b, finally_block, scope))],
        S::If(s) => vec![S::If(ast::IfStmt {
            condition: s.condition.clone(),
            then_branch: inject_finally_before_exits(&s.then_branch, finally_block, scope),
            else_branch: inject_finally_in_optional_block(&s.else_branch, finally_block, scope),
            span: s.span,
        })],
        S::While(s) => vec![S::While(ast::WhileStmt {
            condition: s.condition.clone(),
            body: inject_finally_before_exits(&s.body, finally_block, scope.in_loop()),
            span: s.span,
        })],
        S::DoWhile(s) => vec![S::DoWhile(ast::DoWhileStmt {
            body: inject_finally_before_exits(&s.body, finally_block, scope.in_loop()),
            condition: s.condition.clone(),
            span: s.span,
        })],
        S::WhileLet(s) => vec![S::WhileLet(ast::WhileLetStmt {
            var_name: s.var_name.clone(),
            expr: s.expr.clone(),
            body: inject_finally_before_exits(&s.body, finally_block, scope.in_loop()),
            span: s.span,
        })],
        S::For(s) => vec![S::For(ast::ForStmt {
            var: s.var.clone(),
            iterable: s.iterable.clone(),
            body: inject_finally_before_exits(&s.body, finally_block, scope.in_loop()),
            span: s.span,
        })],
        S::CFor(s) => vec![S::CFor(ast::CForStmt {
            init: s.init.clone(),
            condition: s.condition.clone(),
            increment: s.increment.clone(),
            body: inject_finally_before_exits(&s.body, finally_block, scope.in_loop()),
            span: s.span,
        })],
        S::Switch(s) => vec![S::Switch(ast::SwitchStmt {
            expr: s.expr.clone(),
            cases: s
                .cases
                .iter()
                .map(|c| ast::Case {
                    pattern: c.pattern.clone(),
                    body: inject_finally_before_exits(&c.body, finally_block, scope.in_switch()),
                })
                .collect(),
            default: inject_finally_in_optional_block(&s.default, finally_block, scope.in_switch()),
            span: s.span,
        })],
        S::With(s) => vec![S::With(ast::WithStmt {
            resource_expr: s.resource_expr.clone(),
            var_name: s.var_name.clone(),
            var_type: s.var_type.clone(),
            body: inject_finally_before_exits(&s.body, finally_block, scope),
            span: s.span,
        })],
        S::TryCatch {
            try_block,
            catch_var,
            catch_var_type,
            catch_block,
            span,
        } => vec![S::TryCatch {
            try_block: inject_finally_before_exits(try_block, finally_block, scope),
            catch_var: catch_var.clone(),
            catch_var_type: catch_var_type.clone(),
            catch_block: inject_finally_before_exits(catch_block, finally_block, scope),
            span: *span,
        }],
        other => vec![other.clone()],
    }
}
