//! Canonical, span-free text dump of TIR.
//!
//! Spans are omitted so two lowerings of the same program print identically
//! regardless of source positions, and ids are printed as their interned names
//! so the dump is stable under interning order. The dump is for inspection and
//! differential testing; it is not a parser input format.

use std::fmt;

use crate::ast::{Literal, Operator, RefKind, UnOp};

use super::types::{CallTarget, Capabilities, SimdHint, TirExpr, TirProgram, TirStmt, TirType};

/// Render a program in the canonical TIR dump format.
pub fn dump(program: &TirProgram) -> String {
    program.to_string()
}

impl fmt::Display for TirProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "program")?;
        if !self.globals.is_empty() {
            writeln!(f, "  globals")?;
            for global in &self.globals {
                write!(
                    f,
                    "    {} {}",
                    if global.is_const { "const" } else { "var" },
                    self.name_str(global.name)
                )?;
                if let Some(typ) = &global.typ {
                    write!(f, ": {}", self.type_str(typ))?;
                }
                if let Some(init) = &global.init {
                    write!(f, " = {}", self.expr_str(init))?;
                }
                writeln!(f)?;
            }
        }
        if !self.classes.is_empty() {
            writeln!(f, "  classes")?;
            for class in &self.classes {
                writeln!(f, "    class {}", self.name_str(class.name))?;
                if let Some(parent) = class.parent {
                    let parent_name = self
                        .classes
                        .get(parent.as_u16() as usize)
                        .map(|layout| self.name_str(layout.name))
                        .unwrap_or("<invalid>");
                    writeln!(f, "      parent {}", parent_name)?;
                }
                for field in &class.fields {
                    writeln!(
                        f,
                        "      field {}: {} slot {} offset {}",
                        self.name_str(field.name),
                        self.type_str(&field.typ),
                        field.slot,
                        field.offset
                    )?;
                }
                writeln!(
                    f,
                    "      layout slots {} size {} vtable {}",
                    class.total_slots,
                    class.size_bytes,
                    class.vtable.as_u16()
                )?;
            }
        }
        if !self.vtables.is_empty() {
            writeln!(f, "  vtables")?;
            for (index, vtable) in self.vtables.iter().enumerate() {
                write!(f, "    vtable {} for {}", index, self.name_str(vtable.class))?;
                for (slot, entry) in vtable.entries.iter().enumerate() {
                    let target = self
                        .functions
                        .get(entry.target.as_u16() as usize)
                        .map(|function| self.name_str(function.name))
                        .unwrap_or("<invalid>");
                    write!(f, "\n      {} {} -> {}", slot, self.name_str(entry.method), target)?;
                }
                writeln!(f)?;
            }
        }
        writeln!(f, "  functions")?;
        for function in &self.functions {
            self.write_function(f, function)?;
        }
        Ok(())
    }
}

impl TirProgram {
    fn name_str(&self, id: super::types::NameId) -> &str {
        self.name(id).unwrap_or("<invalid>")
    }

    fn write_function(
        &self,
        f: &mut fmt::Formatter<'_>,
        function: &super::types::TirFunction,
    ) -> fmt::Result {
        write!(f, "    fn {}(", self.name_str(function.name))?;
        for (index, param) in function.params.iter().enumerate() {
            if index > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{}: {}", self.name_str(param.name), self.type_str(&param.typ))?;
        }
        write!(f, ")")?;
        if let Some(return_type) = &function.return_type {
            write!(f, ": {}", self.type_str(return_type))?;
        }
        if function.is_public {
            write!(f, " public")?;
        }
        if !function.capability.is_pure() {
            write!(f, " caps[{}]", capabilities_str(function.capability))?;
        }
        match function.simd {
            SimdHint::None => {}
            SimdHint::Allow => write!(f, " simd[allow]")?,
            SimdHint::Require => write!(f, " simd[require]")?,
        }
        writeln!(f)?;
        self.write_block(f, &function.body, 3)
    }

    fn write_block(&self, f: &mut fmt::Formatter<'_>, body: &[TirStmt], depth: usize) -> fmt::Result {
        for statement in body {
            self.write_stmt(f, statement, depth)?;
        }
        Ok(())
    }

    fn write_stmt(&self, f: &mut fmt::Formatter<'_>, statement: &TirStmt, depth: usize) -> fmt::Result {
        let pad = "  ".repeat(depth);
        match statement {
            TirStmt::Block(body) => {
                writeln!(f, "{}block", pad)?;
                self.write_block(f, body, depth + 1)?;
            }
            TirStmt::Expr(expression) => writeln!(f, "{}expr {}", pad, self.expr_str(expression))?,
            TirStmt::Let { name, typ, init, mutable, .. } => {
                write!(f, "{}{} {}", pad, if *mutable { "var" } else { "let" }, self.name_str(*name))?;
                if let Some(typ) = typ {
                    write!(f, ": {}", self.type_str(typ))?;
                }
                if let Some(init) = init {
                    write!(f, " = {}", self.expr_str(init))?;
                }
                writeln!(f)?;
            }
            TirStmt::Return(value) => {
                write!(f, "{}return", pad)?;
                if let Some(value) = value {
                    write!(f, " {}", self.expr_str(value))?;
                }
                writeln!(f)?;
            }
            TirStmt::Break => writeln!(f, "{}break", pad)?,
            TirStmt::Continue => writeln!(f, "{}continue", pad)?,
            TirStmt::If { cond, then_branch, else_branch, .. } => {
                writeln!(f, "{}if ({})", pad, self.expr_str(cond))?;
                self.write_block(f, then_branch, depth + 1)?;
                if let Some(else_branch) = else_branch {
                    writeln!(f, "{}else", pad)?;
                    self.write_block(f, else_branch, depth + 1)?;
                }
            }
            TirStmt::While { cond, body, simd, .. } => {
                write!(f, "{}while ({})", pad, self.expr_str(cond))?;
                match simd {
                    SimdHint::None => {}
                    SimdHint::Allow => write!(f, " simd[allow]")?,
                    SimdHint::Require => write!(f, " simd[require]")?,
                }
                writeln!(f)?;
                self.write_block(f, body, depth + 1)?;
            }
            TirStmt::For { var, iterable, body, .. } => {
                writeln!(
                    f,
                    "{}for ({} in {})",
                    pad,
                    self.name_str(*var),
                    self.expr_str(iterable)
                )?;
                self.write_block(f, body, depth + 1)?;
            }
        }
        Ok(())
    }

    fn type_str(&self, typ: &TirType) -> String {
        match typ {
            TirType::Named { name, params } => {
                let mut out = self.name_str(*name).to_string();
                if !params.is_empty() {
                    out.push('<');
                    for (index, param) in params.iter().enumerate() {
                        if index > 0 {
                            out.push_str(", ");
                        }
                        out.push_str(&self.type_str(param));
                    }
                    out.push('>');
                }
                out
            }
            TirType::Ref(inner) => format!("&{}", self.type_str(inner)),
            TirType::MutRef(inner) => format!("&mut {}", self.type_str(inner)),
            TirType::Tuple(items) => {
                let rendered: Vec<String> = items.iter().map(|item| self.type_str(item)).collect();
                format!("({})", rendered.join(", "))
            }
        }
    }

    fn target_str(&self, target: &CallTarget) -> String {
        match target {
            CallTarget::Direct(id) => self
                .functions
                .get(id.as_u16() as usize)
                .map(|function| self.name_str(function.name).to_string())
                .unwrap_or_else(|| "<invalid>".to_string()),
            CallTarget::Virtual { vtable, slot } => {
                let class = self
                    .vtables
                    .get(vtable.as_u16() as usize)
                    .map(|table| self.name_str(table.class))
                    .unwrap_or("<invalid>");
                format!("virtual {}#{}", class, slot)
            }
            CallTarget::Native { name } => format!("native:{}", self.name_str(*name)),
            CallTarget::External { name } => format!("external:{}", self.name_str(*name)),
        }
    }

    fn expr_str(&self, expression: &TirExpr) -> String {
        match expression {
            TirExpr::Literal(literal, _) => literal_str(literal),
            TirExpr::Var(name, _) => self.name_str(*name).to_string(),
            TirExpr::This(_) => "this".to_string(),
            TirExpr::Unit(_) => "()".to_string(),
            TirExpr::Unary { op, operand, .. } => {
                format!("({}{})", unop_str(op), self.expr_str(operand))
            }
            TirExpr::Binary { op, left, right, .. } => format!(
                "({} {} {})",
                self.expr_str(left),
                operator_str(op),
                self.expr_str(right)
            ),
            TirExpr::Assign { target, value, .. } => {
                format!("({} = {})", self.expr_str(target), self.expr_str(value))
            }
            TirExpr::Cast { value, typ, .. } => {
                format!("({} as {})", self.expr_str(value), self.type_str(typ))
            }
            TirExpr::Is { value, typ, .. } => {
                format!("({} is {})", self.expr_str(value), self.type_str(typ))
            }
            TirExpr::Ref { value, kind, .. } => {
                let prefix = match kind {
                    RefKind::Immutable => "&",
                    RefKind::Mutable => "&mut ",
                };
                format!("({}{})", prefix, self.expr_str(value))
            }
            TirExpr::Call { target, type_args, args, .. } => {
                let mut out = self.target_str(target);
                if !type_args.is_empty() {
                    out.push('<');
                    for (index, typ) in type_args.iter().enumerate() {
                        if index > 0 {
                            out.push_str(", ");
                        }
                        out.push_str(&self.type_str(typ));
                    }
                    out.push('>');
                }
                out.push('(');
                for (index, arg) in args.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&self.expr_str(arg));
                }
                out.push(')');
                out
            }
            TirExpr::Field { object, field, slot, .. } => match slot {
                Some(slot) => format!(
                    "{}.{}#{}",
                    self.expr_str(object),
                    self.name_str(*field),
                    slot
                ),
                None => format!("{}.{}", self.expr_str(object), self.name_str(*field)),
            },
            TirExpr::New { class, args, .. } => {
                let rendered: Vec<String> = args.iter().map(|arg| self.expr_str(arg)).collect();
                format!("new {}({})", self.name_str(*class), rendered.join(", "))
            }
            TirExpr::Tuple { items, .. } => {
                let rendered: Vec<String> = items.iter().map(|item| self.expr_str(item)).collect();
                format!("({})", rendered.join(", "))
            }
            TirExpr::Ternary { condition, then_expr, else_expr, .. } => format!(
                "({} ? {} : {})",
                self.expr_str(condition),
                self.expr_str(then_expr),
                self.expr_str(else_expr)
            ),
        }
    }
}

fn capabilities_str(capabilities: Capabilities) -> String {
    let mut flags = Vec::new();
    for (flag, label) in [
        (Capabilities::IO, "io"),
        (Capabilities::FILE_SYSTEM, "fs"),
        (Capabilities::NETWORK, "net"),
        (Capabilities::TIME, "time"),
        (Capabilities::RANDOM, "random"),
        (Capabilities::NATIVE, "native"),
        (Capabilities::MUTATION, "mutation"),
    ] {
        if capabilities.contains(flag) {
            flags.push(label);
        }
    }
    flags.join(",")
}

fn literal_str(literal: &Literal) -> String {
    match literal {
        Literal::Int(value) => value.to_string(),
        Literal::Float(value) => format!("{:?}", value),
        Literal::Bool(value) => value.to_string(),
        Literal::Char(value) => format!("{:?}", value),
        Literal::String(value) => format!("{:?}", value),
        Literal::Null => "null".to_string(),
    }
}

fn unop_str(op: &UnOp) -> &'static str {
    match op {
        UnOp::Neg => "-",
        UnOp::Not => "!",
        UnOp::BitNot => "~",
    }
}

fn operator_str(op: &Operator) -> &'static str {
    match op {
        Operator::Add => "+",
        Operator::Sub => "-",
        Operator::Mul => "*",
        Operator::Div => "/",
        Operator::Mod => "%",
        Operator::Eq => "==",
        Operator::Ne => "!=",
        Operator::Lt => "<",
        Operator::Gt => ">",
        Operator::Le => "<=",
        Operator::Ge => ">=",
        Operator::And => "&&",
        Operator::Or => "||",
        Operator::BitAnd => "&",
        Operator::BitOr => "|",
        Operator::BitXor => "^",
        Operator::BitShl => "<<",
        Operator::BitShr => ">>",
        Operator::BitUshr => ">>>",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast;

    fn span() -> ast::Span {
        ast::Span::new(1, 1)
    }

    fn lower(source: &str) -> TirProgram {
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let program = crate::parser::parse(tokens).expect("parse");
        crate::tir::lower(&program).expect("lower")
    }

    #[test]
    fn dump_omits_spans_and_is_stable() {
        let first = lower("public fn main(): void { let x: int = 1; io::println(x); }");
        let second = lower("public fn main(): void {\n  let x: int = 1;\n  io::println(x);\n}");
        assert_eq!(dump(&first), dump(&second));
        assert!(dump(&first).contains("fn main(): void"));
        assert!(dump(&first).contains("var x: int = 1"));
    }

    #[test]
    fn dump_renders_classes_and_vtables() {
        let program = lower(
            "public class Point { public int x; public fn area(): int { return this.x; } }",
        );
        let text = dump(&program);
        assert!(text.contains("class Point"));
        assert!(text.contains("field x: int slot 0 offset 8"));
        assert!(text.contains("vtable 0 for Point"));
        assert!(text.contains("Point.area"));
    }
}
