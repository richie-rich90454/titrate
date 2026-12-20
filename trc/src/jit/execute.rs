// Titrate Alpha 0.2 - JIT tier: executable subset of `main`
//
// This is the smallest real JIT integration: `trc --jit` lowers a supported
// subset of `main` to textual LLVM IR whose entry has the `i64 ()` ABI the
// engine already expects, compiles it through `JitEngine`, and runs it.
//
// The supported subset is deliberately small (integers, booleans, strings used
// only for printing, `let`, assignment, `if`/`while`, `break`/`continue`,
// `return`, and `io::println`). Anything else lowers to an explicit error and
// the caller keeps running the program on the VM; the fallback is never silent.
//
// Calls into the runtime are plain `extern "C"` functions in this module. They
// are mapped into the ORC session by address in `jit/compile.rs`, so the IR
// needs no host symbol lookup.

use std::collections::HashMap;
use std::ffi::{c_char, CStr};

use crate::ast::{Block, Expr, FnDecl, IfStmt, Literal, Operator, Program, Stmt, UnOp, WhileStmt};
use crate::jit::JitEngine;

/// Entry symbol the engine resolves. Matches `compile::entry_symbol("main")`.
const ENTRY: &str = "main_jit_entry";

/// Runtime symbols the lowered IR may reference, paired with their addresses.
/// `compile::JitSession` registers each one before loading the module.
pub(crate) fn helper_symbols() -> Vec<(&'static str, usize)> {
    vec![
        ("trc_jit_print_int", print_int as *const () as usize),
        ("trc_jit_print_bool", print_bool as *const () as usize),
        ("trc_jit_print_str", print_str as *const () as usize),
    ]
}

extern "C" fn print_int(value: i64) {
    println!("{}", value);
}

extern "C" fn print_bool(value: i64) {
    println!("{}", if value != 0 { "true" } else { "false" });
}

extern "C" fn print_str(ptr: i64) {
    if ptr == 0 {
        println!();
        return;
    }
    // Only null-terminated static UTF-8 strings from this module reach here.
    let text = unsafe { CStr::from_ptr(ptr as *const c_char) };
    println!("{}", text.to_string_lossy());
}

/// Compile and run `main` natively.
///
/// `Ok(())` means `main` executed in the JIT. `Err(reason)` means it did not
/// (unsupported construct, unavailable backend, or a compile failure) and the
/// caller must log `reason` and continue on the VM.
pub fn run_main(program: &Program) -> Result<(), String> {
    let main = program
        .declarations
        .iter()
        .find_map(|d| match d {
            crate::ast::Declaration::Function(f) if f.name == "main" => Some(f),
            _ => None,
        })
        .ok_or_else(|| "no 'main' function to compile".to_string())?;

    let ir = lower_main(main)?;
    let engine = JitEngine::new();
    engine.register_module_ir("main", &ir);
    engine
        .compile("main")
        .map_err(|e| format!("could not compile main: {}", e))?;
    engine
        .invoke("main")
        .map_err(|e| format!("could not run compiled main: {}", e))?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    Int,
    Bool,
    Str,
}

#[derive(Clone)]
struct Var {
    slot: String,
    ty: Ty,
}

fn lower_main(main: &FnDecl) -> Result<String, String> {
    if !main.params.is_empty() {
        return Err("main with parameters is not supported".to_string());
    }
    if !main.type_params.is_empty() {
        return Err("generic main is not supported".to_string());
    }
    if main.is_async {
        return Err("async main is not supported".to_string());
    }
    let mut lowerer = Lowerer::new();
    let terminated = lowerer.lower_block(&main.body)?;
    Ok(lowerer.finish(terminated))
}

struct Lowerer {
    /// `alloca` lines, emitted at the top of the entry block.
    allocas: String,
    /// Instructions of the function body.
    body: String,
    /// Global string constants referenced from the body.
    strings: String,
    next_tmp: usize,
    next_label: usize,
    next_slot: usize,
    next_str: usize,
    scopes: Vec<HashMap<String, Var>>,
    /// (break target, continue target) for each enclosing loop.
    loops: Vec<(String, String)>,
}

impl Lowerer {
    fn new() -> Self {
        Self {
            allocas: String::new(),
            body: String::new(),
            strings: String::new(),
            next_tmp: 0,
            next_label: 0,
            next_slot: 0,
            next_str: 0,
            scopes: vec![HashMap::new()],
            loops: Vec::new(),
        }
    }

    fn fresh(&mut self) -> String {
        let name = format!("%t{}", self.next_tmp);
        self.next_tmp += 1;
        name
    }

    fn label(&mut self) -> String {
        let name = format!("L{}", self.next_label);
        self.next_label += 1;
        name
    }

    fn emit(&mut self, line: String) {
        self.body.push_str("  ");
        self.body.push_str(&line);
        self.body.push('\n');
    }

    fn label_line(&mut self, label: &str) {
        self.body.push_str(label);
        self.body.push_str(":\n");
    }

    fn finish(self, terminated: bool) -> String {
        let mut out = self.strings;
        out.push_str("declare void @trc_jit_print_int(i64)\n");
        out.push_str("declare void @trc_jit_print_bool(i64)\n");
        out.push_str("declare void @trc_jit_print_str(i64)\n");
        out.push_str(&format!("define i64 @{}() {{\nentry:\n", ENTRY));
        out.push_str(&self.allocas);
        out.push_str(&self.body);
        if !terminated {
            out.push_str("  ret i64 0\n");
        }
        out.push_str("}\n");
        out
    }

    /// Lower a block. Returns whether it ended in a terminator (`return`,
    /// `break`, `continue`), in which case the caller must not emit after it.
    fn lower_block(&mut self, block: &Block) -> Result<bool, String> {
        self.scopes.push(HashMap::new());
        let mut terminated = false;
        for stmt in block {
            if terminated {
                break;
            }
            terminated = self.lower_stmt(stmt)?;
        }
        self.scopes.pop();
        Ok(terminated)
    }

    fn lower_stmt(&mut self, stmt: &Stmt) -> Result<bool, String> {
        match stmt {
            Stmt::Block(block) => self.lower_block(block),
            Stmt::Expr(expr) => {
                self.lower_expr(expr)?;
                Ok(false)
            }
            Stmt::VarDecl(decl) | Stmt::ConstDecl(decl) => {
                let (value, ty) = match &decl.init {
                    Some(init) => self.lower_expr(init)?,
                    None => ("0".to_string(), Ty::Int),
                };
                let var = self.declare_var(&decl.name, ty);
                self.emit(format!("store i64 {}, ptr {}", value, var.slot));
                Ok(false)
            }
            Stmt::If(ifs) => self.lower_if(ifs),
            Stmt::While(wh) => self.lower_while(wh),
            Stmt::Return(expr) => {
                let value = match expr {
                    Some(expr) => self.lower_expr(expr)?.0,
                    None => "0".to_string(),
                };
                self.emit(format!("ret i64 {}", value));
                Ok(true)
            }
            Stmt::Break => {
                let target = self
                    .loops
                    .last()
                    .map(|(brk, _)| brk.clone())
                    .ok_or_else(|| "'break' outside a loop".to_string())?;
                self.emit(format!("br label %{}", target));
                Ok(true)
            }
            Stmt::Continue => {
                let target = self
                    .loops
                    .last()
                    .map(|(_, cont)| cont.clone())
                    .ok_or_else(|| "'continue' outside a loop".to_string())?;
                self.emit(format!("br label %{}", target));
                Ok(true)
            }
            other => Err(format!("unsupported statement: {}", stmt_kind(other))),
        }
    }

    fn lower_if(&mut self, ifs: &IfStmt) -> Result<bool, String> {
        let (cond, _) = self.lower_expr(&ifs.condition)?;
        let condition = self.as_condition(&cond);
        let then_label = self.label();
        let else_label = self.label();
        let merge_label = self.label();
        let next = if ifs.else_branch.is_some() { &else_label } else { &merge_label };
        self.emit(format!(
            "br i1 {}, label %{}, label %{}",
            condition, then_label, next
        ));

        self.label_line(&then_label);
        if !self.lower_block(&ifs.then_branch)? {
            self.emit(format!("br label %{}", merge_label));
        }

        if let Some(else_branch) = &ifs.else_branch {
            self.label_line(&else_label);
            if !self.lower_block(else_branch)? {
                self.emit(format!("br label %{}", merge_label));
            }
        }

        self.label_line(&merge_label);
        Ok(false)
    }

    fn lower_while(&mut self, wh: &WhileStmt) -> Result<bool, String> {
        let head_label = self.label();
        let body_label = self.label();
        let exit_label = self.label();

        self.emit(format!("br label %{}", head_label));
        self.label_line(&head_label);
        let (cond, _) = self.lower_expr(&wh.condition)?;
        let condition = self.as_condition(&cond);
        self.emit(format!(
            "br i1 {}, label %{}, label %{}",
            condition, body_label, exit_label
        ));

        self.label_line(&body_label);
        self.loops.push((exit_label.clone(), head_label.clone()));
        let terminated = self.lower_block(&wh.body);
        self.loops.pop();
        if !terminated? {
            self.emit(format!("br label %{}", head_label));
        }

        self.label_line(&exit_label);
        Ok(false)
    }

    fn declare_var(&mut self, name: &str, ty: Ty) -> Var {
        let slot = format!("%v{}.{}", self.next_slot, sanitize(name));
        self.next_slot += 1;
        self.allocas.push_str(&format!("  {} = alloca i64\n", slot));
        let var = Var { slot, ty };
        self.scopes
            .last_mut()
            .expect("a scope is always open")
            .insert(name.to_string(), var.clone());
        var
    }

    fn lookup(&self, name: &str) -> Result<Var, String> {
        for scope in self.scopes.iter().rev() {
            if let Some(var) = scope.get(name) {
                return Ok(var.clone());
            }
        }
        Err(format!("unknown variable '{}'", name))
    }

    /// Normalize an `i64` value to the `i1` a branch needs.
    fn as_condition(&mut self, operand: &str) -> String {
        let cond = self.fresh();
        self.emit(format!("{} = icmp ne i64 {}, 0", cond, operand));
        cond
    }

    fn string_global(&mut self, text: &str) -> String {
        let name = format!("@.str.{}", self.next_str);
        self.next_str += 1;
        let bytes = text.as_bytes();
        let mut escaped = String::new();
        for &b in bytes {
            match b {
                b'\\' => escaped.push_str("\\5C"),
                b'"' => escaped.push_str("\\22"),
                0x20..=0x7e => escaped.push(b as char),
                _ => escaped.push_str(&format!("\\{:02X}", b)),
            }
        }
        self.strings.push_str(&format!(
            "{} = private unnamed_addr constant [{} x i8] c\"{}\\00\", align 1\n",
            name,
            bytes.len() + 1,
            escaped
        ));
        name
    }

    fn lower_expr(&mut self, expr: &Expr) -> Result<(String, Ty), String> {
        match expr {
            Expr::Literal(lit, _) => match lit {
                Literal::Int(n) => Ok((n.to_string(), Ty::Int)),
                Literal::Bool(b) => Ok(((if *b { "1" } else { "0" }).to_string(), Ty::Bool)),
                Literal::String(s) => {
                    let global = self.string_global(s);
                    let tmp = self.fresh();
                    self.emit(format!("{} = ptrtoint ptr {} to i64", tmp, global));
                    Ok((tmp, Ty::Str))
                }
                other => Err(format!("unsupported literal: {:?}", other)),
            },
            Expr::Identifier(name, _) => {
                let var = self.lookup(name)?;
                let tmp = self.fresh();
                self.emit(format!("{} = load i64, ptr {}", tmp, var.slot));
                Ok((tmp, var.ty))
            }
            Expr::Binary(left, op, right, _) => self.lower_binary(left, op, right),
            Expr::Unary(op, operand, _) => {
                let (value, _ty) = self.lower_expr(operand)?;
                let tmp = self.fresh();
                match op {
                    UnOp::Neg => {
                        self.emit(format!("{} = sub i64 0, {}", tmp, value));
                        Ok((tmp, Ty::Int))
                    }
                    UnOp::BitNot => {
                        self.emit(format!("{} = xor i64 {}, -1", tmp, value));
                        Ok((tmp, Ty::Int))
                    }
                    UnOp::Not => {
                        let cmp = self.fresh();
                        self.emit(format!("{} = icmp eq i64 {}, 0", cmp, value));
                        self.emit(format!("{} = zext i1 {} to i64", tmp, cmp));
                        Ok((tmp, Ty::Bool))
                    }
                }
            }
            Expr::Call(callee, args, _, _) if is_io_println(callee) => {
                if args.len() > 1 {
                    return Err("io::println with more than one argument".to_string());
                }
                match args.first() {
                    None => {
                        let global = self.string_global("");
                        let ptr = self.fresh();
                        self.emit(format!("{} = ptrtoint ptr {} to i64", ptr, global));
                        self.emit(format!("call void @trc_jit_print_str(i64 {})", ptr));
                    }
                    Some(arg) => {
                        let (value, ty) = self.lower_expr(arg)?;
                        let helper = match ty {
                            Ty::Int => "trc_jit_print_int",
                            Ty::Bool => "trc_jit_print_bool",
                            Ty::Str => "trc_jit_print_str",
                        };
                        self.emit(format!("call void @{}(i64 {})", helper, value));
                    }
                }
                Ok(("0".to_string(), Ty::Int))
            }
            Expr::Call(callee, _, _, _) => Err(format!(
                "unsupported call: {}",
                callee_kind(callee)
            )),
            Expr::Assign(target, value, _) => {
                let (operand, ty) = self.lower_expr(value)?;
                match &**target {
                    Expr::Identifier(name, _) => {
                        let var = self.lookup(name)?;
                        if var.ty != ty {
                            return Err(format!("variable '{}' changes type", name));
                        }
                        self.emit(format!("store i64 {}, ptr {}", operand, var.slot));
                        Ok((operand, ty))
                    }
                    _ => Err("unsupported assignment target".to_string()),
                }
            }
            Expr::Ternary { condition, then_expr, else_expr, .. } => {
                let (cond, _) = self.lower_expr(condition)?;
                let condition = self.as_condition(&cond);
                let then_label = self.label();
                let else_label = self.label();
                let merge_label = self.label();
                let slot = format!("%tern{}", self.next_slot);
                self.next_slot += 1;
                self.allocas.push_str(&format!("  {} = alloca i64\n", slot));

                self.emit(format!(
                    "br i1 {}, label %{}, label %{}",
                    condition, then_label, else_label
                ));
                self.label_line(&then_label);
                let (then_value, then_ty) = self.lower_expr(then_expr)?;
                self.emit(format!("store i64 {}, ptr {}", then_value, slot));
                self.emit(format!("br label %{}", merge_label));

                self.label_line(&else_label);
                let (else_value, else_ty) = self.lower_expr(else_expr)?;
                if then_ty != else_ty {
                    return Err("ternary branches have different types".to_string());
                }
                self.emit(format!("store i64 {}, ptr {}", else_value, slot));
                self.emit(format!("br label %{}", merge_label));

                self.label_line(&merge_label);
                let result = self.fresh();
                self.emit(format!("{} = load i64, ptr {}", result, slot));
                Ok((result, then_ty))
            }
            other => Err(format!("unsupported expression: {}", expr_kind(other))),
        }
    }

    fn lower_binary(&mut self, left: &Expr, op: &Operator, right: &Expr) -> Result<(String, Ty), String> {
        let (lhs, lhs_ty) = self.lower_expr(left)?;
        let (rhs, rhs_ty) = self.lower_expr(right)?;
        if lhs_ty == Ty::Str || rhs_ty == Ty::Str {
            return Err("binary operators on strings are not supported".to_string());
        }
        let tmp = self.fresh();
        let (instruction, ty) = match op {
            Operator::Add => (format!("{} = add i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::Sub => (format!("{} = sub i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::Mul => (format!("{} = mul i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::Div => (format!("{} = sdiv i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::Mod => (format!("{} = srem i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::BitAnd => (format!("{} = and i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::BitOr => (format!("{} = or i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::BitXor => (format!("{} = xor i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::BitShl => (format!("{} = shl i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::BitShr => (format!("{} = ashr i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::BitUshr => (format!("{} = lshr i64 {}, {}", tmp, lhs, rhs), Ty::Int),
            Operator::And | Operator::Or => {
                let a = self.as_condition(&lhs);
                let b = self.as_condition(&rhs);
                let opcode = if matches!(op, Operator::And) { "and" } else { "or" };
                self.emit(format!("{} = {} i1 {}, {}", tmp, opcode, a, b));
                return Ok((tmp, Ty::Bool));
            }
            Operator::Eq | Operator::Ne | Operator::Lt | Operator::Gt | Operator::Le | Operator::Ge => {
                let predicate = match op {
                    Operator::Eq => "eq",
                    Operator::Ne => "ne",
                    Operator::Lt => "slt",
                    Operator::Gt => "sgt",
                    Operator::Le => "sle",
                    Operator::Ge => "sge",
                    _ => unreachable!(),
                };
                let cmp = self.fresh();
                self.emit(format!("{} = icmp {} i64 {}, {}", cmp, predicate, lhs, rhs));
                let zero_extended = self.fresh();
                self.emit(format!("{} = zext i1 {} to i64", zero_extended, cmp));
                return Ok((zero_extended, Ty::Bool));
            }
        };
        self.emit(instruction);
        Ok((tmp, ty))
    }
}

fn is_io_println(callee: &Expr) -> bool {
    match callee {
        Expr::Identifier(name, _) => name == "println",
        Expr::MemberAccess(base, name, _) => {
            name == "println" && matches!(&**base, Expr::Identifier(module, _) if module == "io")
        }
        _ => false,
    }
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect()
}

fn callee_kind(callee: &Expr) -> String {
    match callee {
        Expr::Identifier(name, _) => name.clone(),
        Expr::MemberAccess(base, name, _) => format!("{}.{}", expr_kind(base), name),
        other => expr_kind(other).to_string(),
    }
}

fn stmt_kind(stmt: &Stmt) -> &'static str {
    match stmt {
        Stmt::Block(_) => "block",
        Stmt::Expr(_) => "expression",
        Stmt::If(_) => "if",
        Stmt::While(_) => "while",
        Stmt::DoWhile(_) => "do-while",
        Stmt::WhileLet(_) => "while-let",
        Stmt::For(_) => "for",
        Stmt::CFor(_) => "c-style for",
        Stmt::Return(_) => "return",
        Stmt::Break => "break",
        Stmt::Continue => "continue",
        Stmt::Switch(_) => "switch",
        Stmt::With(_) => "with",
        Stmt::VarDecl(_) => "variable declaration",
        Stmt::ConstDecl(_) => "constant declaration",
        Stmt::TupleDestructure { .. } => "tuple destructuring",
        Stmt::Throw(..) => "throw",
        Stmt::TryCatch { .. } => "try/catch",
    }
}

fn expr_kind(expr: &Expr) -> &'static str {
    match expr {
        Expr::Literal(..) => "literal",
        Expr::Identifier(..) => "identifier",
        Expr::Binary(..) => "binary expression",
        Expr::Unary(..) => "unary expression",
        Expr::Call(..) => "call",
        Expr::MemberAccess(..) => "member access",
        Expr::Index(..) => "index",
        Expr::New(..) => "object construction",
        Expr::This(..) => "this",
        Expr::Super(..) => "super",
        Expr::OwnedDeref(..) => "owned dereference",
        Expr::OwnedBox(..) => "owned box",
        Expr::RegionAlloc(..) => "region allocation",
        Expr::RefExpr(..) => "reference",
        Expr::UnsafeBlock(..) => "unsafe block",
        Expr::RegionBlock(..) => "region block",
        Expr::ErrorPropagation(..) => "error propagation",
        Expr::Cast(..) => "cast",
        Expr::Is(..) => "type check",
        Expr::StaticCall { .. } => "static call",
        Expr::Assign(..) => "assignment",
        Expr::Ternary { .. } => "ternary",
        Expr::Range(..) => "range",
        Expr::RangeInclusive(..) => "inclusive range",
        Expr::Unit(..) => "unit",
        Expr::Tuple(..) => "tuple",
        Expr::Closure { .. } => "closure",
        _ => "unsupported expression",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyzer;
    use crate::lexer;
    use crate::parser;

    fn lower(source: &str) -> Result<String, String> {
        let tokens = lexer::tokenize(source).map_err(|e| e.to_string())?;
        let ast = parser::parse(tokens).map_err(|e| e.to_string())?;
        let typed = analyzer::analyze(&ast).map_err(|errs| errs.join("\n"))?;
        let main = typed
            .declarations
            .iter()
            .find_map(|d| match d {
                crate::ast::Declaration::Function(f) if f.name == "main" => Some(f),
                _ => None,
            })
            .ok_or_else(|| "no main".to_string())?;
        lower_main(main)
    }

    #[test]
    fn lowers_arithmetic_and_printing_to_ir() {
        let ir = lower(
            "public fn main(): void {\n\
             io::println(\"hello\");\n\
             let x = 2 + 3 * 4;\n\
             io::println(x);\n\
             }",
        )
        .expect("supported program should lower");
        assert!(ir.contains("define i64 @main_jit_entry()"));
        assert!(ir.contains("call void @trc_jit_print_str(i64"));
        assert!(ir.contains("call void @trc_jit_print_int(i64"));
        assert!(ir.contains("mul i64"));
        assert!(ir.contains("add i64"));
    }

    #[test]
    fn lowers_loops_without_phi_nodes() {
        let ir = lower(
            "public fn main(): void {\n\
             var i: int = 0;\n\
             while (i < 3) {\n\
             io::println(i);\n\
             i = i + 1;\n\
             }\n\
             }",
        )
        .expect("loop should lower");
        assert!(ir.contains("icmp slt i64"));
        assert!(ir.contains("br i1"));
        assert!(ir.contains("alloca i64"));
    }

    #[test]
    fn unsupported_constructs_are_rejected_with_a_reason() {
        let err = lower(
            "public fn add(a: int, b: int): int { return a + b; }\n\
             public fn main(): void { io::println(add(2, 3)); }",
        )
        .expect_err("calls to user functions are outside the subset");
        assert!(err.contains("unsupported call"), "unexpected error: {}", err);
    }

    #[test]
    fn escaped_strings_are_encoded_for_ir() {
        let mut lowerer = Lowerer::new();
        let name = lowerer.string_global("a\"b\\c\n");
        assert_eq!(name, "@.str.0");
        assert!(lowerer.strings.contains("c\"a\\22b\\5Cc\\0A\\00\""));
    }
}
