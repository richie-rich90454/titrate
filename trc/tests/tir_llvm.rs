//! Differential test for the first TIR -> LLVM lowering slice.
//!
//! One small Titrate program is lowered twice: through the AST-based LLVM
//! backend and through TIR (`tir::lower` then
//! `codegen::llvm::tir_lower::compile_tir_to_ir_text`). The TIR path verifies
//! its module before returning the IR. For every function the test then
//! compares:
//!
//! - the LLVM signature (name, linkage, parameter and return types), and
//! - the multiset of computational instructions (`add`, `sub`, `mul`, `icmp`,
//!   ...), ignoring memory and control-flow bookkeeping that legitimately
//!   differs between the two lowerings (alloca placement, the AST path's
//!   self-tail-call trampoline block, block naming).

use std::path::Path;

use trc::{analyzer, ast, codegen::llvm, lexer, parser, tir};

const SOURCE: &str = r#"
public fn compute(x: int, y: int): int {
    let sum: int = x + y;
    let diff: int = x - y;
    if (sum > diff) {
        return sum * 2;
    } else {
        return diff + 1;
    }
}

public fn main(): void {
    let a: int = 3;
    let b: int = 4;
    let c: int = a + b;
    var acc: int = c;
    acc = acc + 1;
    if (c > 10) {
        let d: int = c - 1;
    } else {
        let d: int = c + 1;
    }
}
"#;

/// Instructions compared between the two lowerings: pure computation, not
/// memory access or branching.
const COMPUTATIONAL: &[&str] = &[
    "add", "sub", "mul", "sdiv", "udiv", "srem", "urem", "icmp", "fcmp", "and", "or", "xor", "shl",
    "lshr", "ashr", "select", "zext", "sext", "trunc", "fadd", "fsub", "fmul", "fdiv", "frem",
    "fneg",
];

fn parse(source: &str) -> ast::Program {
    let tokens = lexer::tokenize(source).expect("tokenize");
    parser::parse(tokens).expect("parse")
}

fn ast_ir(program: &ast::Program) -> String {
    let typed = analyzer::analyze(program).expect("analyze");
    llvm::compile_to_ir_text(&typed, Path::new(env!("CARGO_MANIFEST_DIR"))).expect("AST path")
}

fn tir_ir(program: &ast::Program) -> String {
    let lowered = tir::lower(program).expect("TIR lowering");
    lowered.validate().expect("valid TIR");
    llvm::tir_lower::compile_tir_to_ir_text(&lowered).expect("TIR -> LLVM")
}

/// The complete `define` block for `name`, from its signature to the closing brace.
fn define_block<'a>(ir: &'a str, name: &str) -> &'a str {
    let marker = format!("@{}(", name);
    let at = ir
        .find(&marker)
        .unwrap_or_else(|| panic!("no definition of {} in:\n{}", name, ir));
    let start = ir[..at].rfind("define ").unwrap_or(at);
    let block = &ir[start..];
    let end = block.find("\n}").map(|index| index + 2).unwrap_or(block.len());
    &block[..end]
}

fn signature(block: &str) -> &str {
    block
        .lines()
        .next()
        .expect("definition has a signature line")
        .split(" {")
        .next()
        .expect("signature before body")
        .trim_end()
}

fn computational_ops(block: &str) -> Vec<String> {
    let mut ops: Vec<String> = block
        .lines()
        .filter_map(|line| line.split_once(" = "))
        .filter_map(|(_, rhs)| rhs.split_whitespace().next())
        .filter(|op| COMPUTATIONAL.contains(op))
        .map(str::to_string)
        .collect();
    ops.sort();
    ops
}

#[test]
fn tir_llvm_slice_matches_ast_structure() {
    let program = parse(SOURCE);
    let from_ast = ast_ir(&program);
    let from_tir = tir_ir(&program);

    for name in ["compute", "main"] {
        let ast_block = define_block(&from_ast, name);
        let tir_block = define_block(&from_tir, name);
        assert_eq!(
            signature(ast_block),
            signature(tir_block),
            "signature of {} differs.\nAST:\n{}\nTIR:\n{}",
            name,
            from_ast,
            from_tir
        );
        assert_eq!(
            computational_ops(ast_block),
            computational_ops(tir_block),
            "computational instructions of {} differ.\nAST:\n{}\nTIR:\n{}",
            name,
            from_ast,
            from_tir
        );
    }
}

#[test]
fn tir_llvm_if_emits_branch_and_merge_blocks() {
    let program = parse(SOURCE);
    let ir = tir_ir(&program);
    let main = define_block(&ir, "main");
    assert!(main.contains("tir.if.then:"), "{}", main);
    assert!(main.contains("tir.if.else:"), "{}", main);
    assert!(main.contains("tir.if.end:"), "{}", main);
    assert!(main.contains("br i1"), "{}", main);
}

#[test]
fn tir_llvm_slice_rejects_unproven_constructs() {
    let source = r#"
        public fn main(): void {
            var i: int = 0;
            while (i < 3) {
                i = i + 1;
            }
        }
    "#;
    let program = parse(source);
    let lowered = tir::lower(&program).expect("TIR lowers while loops");
    let error = llvm::tir_lower::compile_tir_to_ir_text(&lowered)
        .expect_err("the first slice rejects loops");
    assert!(error.contains("loops are not supported"), "{}", error);
}
