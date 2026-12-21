// Regression tests: int literals and int constant folding must use the same
// i32 width and wrapping semantics as runtime `int` arithmetic.
use super::su;
use super::super::Compiler;
use crate::ast;
use crate::bytecode::chunk::Chunk;
use crate::bytecode::opcodes::OpCode;

fn push_i32(chunk: &mut Chunk, value: i32) {
    chunk.write_opcode(OpCode::PUSH_I32, 1);
    chunk.code.extend_from_slice(&value.to_be_bytes());
    chunk.source_lines.extend_from_slice(&[1; 4]);
}

fn push_i64(chunk: &mut Chunk, value: i64) {
    chunk.write_opcode(OpCode::PUSH_I64, 1);
    chunk.code.extend_from_slice(&value.to_be_bytes());
    chunk.source_lines.extend_from_slice(&[1; 8]);
}

fn fold_i32(a: i32, b: i32, op: OpCode) -> Chunk {
    let mut chunk = Chunk::new();
    push_i32(&mut chunk, a);
    push_i32(&mut chunk, b);
    chunk.write_opcode(op, 1);
    chunk.write_opcode(OpCode::RET, 1);
    Compiler::fold_constants_chunk(&mut chunk);
    chunk
}

fn fold_i64(a: i64, b: i64, op: OpCode) -> Chunk {
    let mut chunk = Chunk::new();
    push_i64(&mut chunk, a);
    push_i64(&mut chunk, b);
    chunk.write_opcode(op, 1);
    chunk.write_opcode(OpCode::RET, 1);
    Compiler::fold_constants_chunk(&mut chunk);
    chunk
}

fn opcodes(chunk: &Chunk) -> Vec<OpCode> {
    Compiler::decode_instructions(chunk)
        .into_iter()
        .map(|instr| instr.opcode)
        .collect()
}

fn folded_i32(chunk: &Chunk) -> i32 {
    let instr = Compiler::decode_instructions(chunk)
        .into_iter()
        .find(|instr| instr.opcode == OpCode::PUSH_I32)
        .expect("folded chunk should push an i32");
    assert!(
        !opcodes(chunk).contains(&OpCode::PUSH_I64),
        "int fold must not widen to long"
    );
    i32::from_be_bytes(instr.operands[..4].try_into().unwrap())
}

fn folded_i64(chunk: &Chunk) -> i64 {
    let instr = Compiler::decode_instructions(chunk)
        .into_iter()
        .find(|instr| instr.opcode == OpCode::PUSH_I64)
        .expect("folded chunk should push an i64");
    i64::from_be_bytes(instr.operands[..8].try_into().unwrap())
}

fn compile_expr(expr: ast::Expr) -> Chunk {
    let program = ast::Program {
        imports: vec![],
        declarations: vec![ast::Declaration::Function(ast::FnDecl {
            access: ast::Access::Public,
            name: "main".to_string(),
            type_params: vec![],
            params: vec![],
            return_type: Some(ast::Type::simple("void")),
            body: vec![ast::Stmt::Expr(expr)],
            sugar: false,
            is_async: false,
            where_clause: vec![],
            span: su(),
        })],
    };
    let mut compiler = Compiler::new();
    let compiled = compiler.compile(&program).expect("compilation should succeed");
    compiled.functions.iter()
        .find(|f| f.name == "main")
        .expect("compiled program should contain main")
        .chunk.clone()
}

fn int_binary(a: i64, op: ast::Operator, b: i64) -> ast::Expr {
    ast::Expr::Binary(
        Box::new(ast::Expr::Literal(ast::Literal::Int(a), su())),
        op,
        Box::new(ast::Expr::Literal(ast::Literal::Int(b), su())),
        su(),
    )
}

#[test]
fn int_literal_is_i32() {
    let chunk = compile_expr(ast::Expr::Literal(ast::Literal::Int(42), su()));
    let ops = opcodes(&chunk);
    assert!(ops.contains(&OpCode::PUSH_I32), "int literal should push i32");
    assert!(!ops.contains(&OpCode::PUSH_I64), "int literal must not push i64");
}

#[test]
fn literal_beyond_i32_stays_long() {
    let chunk = compile_expr(ast::Expr::Literal(ast::Literal::Int(i32::MAX as i64 + 1), su()));
    let ops = opcodes(&chunk);
    assert!(ops.contains(&OpCode::PUSH_I64), "out-of-range literal should stay i64");
    assert!(!ops.contains(&OpCode::PUSH_I32), "out-of-range literal cannot be i32");
}

#[test]
fn int_add_uses_i32_and_folds_to_i32() {
    let chunk = compile_expr(int_binary(1, ast::Operator::Add, 2));
    let ops = opcodes(&chunk);
    assert!(!ops.contains(&OpCode::ADD_I64), "int add must not use ADD_I64");
    assert!(!ops.contains(&OpCode::ADD_I32), "constant add should be folded");
    assert_eq!(folded_i32(&chunk), 3);
}

#[test]
fn int_shift_uses_i32() {
    // 1 << 32 is int arithmetic: the shift count masks to 0, so the result is 1.
    let chunk = compile_expr(int_binary(1, ast::Operator::BitShl, 32));
    let ops = opcodes(&chunk);
    assert!(ops.contains(&OpCode::SHL_I32), "int shift should use SHL_I32");
    assert!(!ops.contains(&OpCode::SHL_I64), "int shift must not use SHL_I64");
}

#[test]
fn fold_i32_add_wraps_on_overflow() {
    let chunk = fold_i32(i32::MAX, 1, OpCode::ADD_I32);
    assert_eq!(folded_i32(&chunk), i32::MIN, "i32 add must wrap, not saturate");
}

#[test]
fn fold_i32_sub_wraps_on_overflow() {
    let chunk = fold_i32(i32::MIN, 1, OpCode::SUB_I32);
    assert_eq!(folded_i32(&chunk), i32::MAX, "i32 sub must wrap, not saturate");
}

#[test]
fn fold_i32_mul_wraps_on_overflow() {
    let chunk = fold_i32(65536, 65536, OpCode::MUL_I32);
    assert_eq!(folded_i32(&chunk), 0, "i32 mul must wrap modulo 2^32");
}

#[test]
fn fold_i32_negative_operands() {
    let chunk = fold_i32(-2147483647, 1, OpCode::SUB_I32);
    assert_eq!(folded_i32(&chunk), i32::MIN);
}

#[test]
fn fold_i64_keeps_long_width() {
    let chunk = fold_i64(i64::MAX, 1, OpCode::ADD_I64);
    assert_eq!(folded_i64(&chunk), i64::MIN, "i64 add must wrap at 64 bits");
}
