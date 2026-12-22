// Integration tests for the bytecode verifier.

use trc::bytecode::frame::FunctionDef;
use trc::bytecode::{
    verify_program, Chunk, CompiledProgram, Compiler, OpCode, VerifyErrorKind,
};
use trc::{lexer, parser};

fn function(name: &str, local_count: usize, chunk: Chunk) -> FunctionDef {
    FunctionDef {
        name: name.to_string(),
        arity: 0,
        chunk,
        is_method: false,
        is_constructor: false,
        local_count,
        param_types: Vec::new(),
    }
}

fn program(functions: Vec<FunctionDef>) -> CompiledProgram {
    CompiledProgram {
        functions,
        classes: Vec::new(),
        enums: Vec::new(),
        native_names: Vec::new(),
        global_count: 16,
    }
}

fn compile_source(src: &str) -> CompiledProgram {
    let tokens = lexer::tokenize(src).expect("lex error");
    let ast = parser::parse(tokens).expect("parse error");
    let mut compiler = Compiler::new();
    compiler.compile(&ast).expect("compiler error")
}

#[test]
fn valid_compiled_program_passes() {
    let program = compile_source(
        "public fn add(a: int, b: int): int { return a + b; }\n\
         public fn classify(n: int): int {\n\
             if (n > 0) { return 1; } else if (n == 0) { return 0; } else { return -1; }\n\
         }\n\
         public fn main(): void {\n\
             var total: int = 0;\n\
             var i: int = 0;\n\
             while (i < 10) {\n\
                 total = add(total, classify(i));\n\
                 i = i + 1;\n\
             }\n\
         }\n",
    );
    verify_program(&program).expect("a compiler-produced program must verify");
}

#[test]
fn bad_jump_target_is_rejected() {
    let mut chunk = Chunk::new();
    chunk.write_opcode(OpCode::JMP, 0);
    chunk.write_i32(100, 0);

    let err = verify_program(&program(vec![function("bad_jump", 0, chunk)]))
        .expect_err("out-of-range jump must be rejected");
    assert!(
        matches!(err.kind, VerifyErrorKind::JumpOutOfRange { .. }),
        "unexpected error: {:?}",
        err.kind
    );
}

#[test]
fn jump_to_non_boundary_is_rejected() {
    let mut chunk = Chunk::new();
    chunk.write_opcode(OpCode::JMP, 0);
    chunk.write_i32(1, 0); // target = 5 + 1 = 6, inside the PUSH_I32 below
    chunk.write_opcode(OpCode::PUSH_I32, 0);
    chunk.write_i32(0, 0);
    chunk.write_opcode(OpCode::POP, 0);
    chunk.write_opcode(OpCode::PUSH_VOID, 0);
    chunk.write_opcode(OpCode::RET, 0);

    let err = verify_program(&program(vec![function("misaligned", 0, chunk)]))
        .expect_err("misaligned jump must be rejected");
    assert!(
        matches!(err.kind, VerifyErrorKind::JumpNotBoundary { .. }),
        "unexpected error: {:?}",
        err.kind
    );
}

#[test]
fn out_of_range_local_is_rejected() {
    let mut chunk = Chunk::new();
    chunk.write_opcode(OpCode::LOAD_LOCAL, 0);
    chunk.write_u8(3, 0);
    chunk.write_opcode(OpCode::POP, 0);
    chunk.write_opcode(OpCode::PUSH_VOID, 0);
    chunk.write_opcode(OpCode::RET, 0);

    let err = verify_program(&program(vec![function("bad_local", 1, chunk)]))
        .expect_err("local index out of range must be rejected");
    assert!(
        matches!(err.kind, VerifyErrorKind::LocalIndexOutOfRange { index: 3, local_count: 1, .. }),
        "unexpected error: {:?}",
        err.kind
    );
}

#[test]
fn out_of_range_string_is_rejected() {
    let mut chunk = Chunk::new();
    chunk.write_opcode(OpCode::PUSH_STRING, 0);
    chunk.write_u16(7, 0); // string table is empty
    chunk.write_opcode(OpCode::POP, 0);
    chunk.write_opcode(OpCode::PUSH_VOID, 0);
    chunk.write_opcode(OpCode::RET, 0);

    let err = verify_program(&program(vec![function("bad_string", 0, chunk)]))
        .expect_err("string index out of range must be rejected");
    assert!(
        matches!(err.kind, VerifyErrorKind::StringIndexOutOfRange { .. }),
        "unexpected error: {:?}",
        err.kind
    );
}

#[test]
fn stack_underflow_is_rejected() {
    let mut chunk = Chunk::new();
    chunk.write_opcode(OpCode::POP, 0);
    chunk.write_opcode(OpCode::PUSH_VOID, 0);
    chunk.write_opcode(OpCode::RET, 0);

    let err = verify_program(&program(vec![function("underflow", 0, chunk)]))
        .expect_err("stack underflow must be rejected");
    assert!(
        matches!(err.kind, VerifyErrorKind::StackUnderflow { .. }),
        "unexpected error: {:?}",
        err.kind
    );
}

#[test]
fn merge_height_mismatch_is_rejected() {
    let mut chunk = Chunk::new();
    // 0: PUSH_NULL            (h = 1)
    chunk.write_opcode(OpCode::PUSH_NULL, 0);
    // 1: JMP_IF_FALSE +7 -> target 13 (h = 0)
    chunk.write_opcode(OpCode::JMP_IF_FALSE, 0);
    chunk.write_i32(7, 0);
    // 6: PUSH_NULL            (h = 1)
    chunk.write_opcode(OpCode::PUSH_NULL, 0);
    // 7: PUSH_NULL            (h = 2)
    chunk.write_opcode(OpCode::PUSH_NULL, 0);
    // 8: JMP +0 -> target 13  (h = 2)
    chunk.write_opcode(OpCode::JMP, 0);
    chunk.write_i32(0, 0);
    // 13: merge point
    chunk.write_opcode(OpCode::PUSH_VOID, 0);
    chunk.write_opcode(OpCode::RET, 0);

    let err = verify_program(&program(vec![function("merge", 0, chunk)]))
        .expect_err("merge height mismatch must be rejected");
    assert!(
        matches!(err.kind, VerifyErrorKind::StackHeightMismatch { .. }),
        "unexpected error: {:?}",
        err.kind
    );
}

#[test]
fn falling_off_the_end_is_rejected() {
    let mut chunk = Chunk::new();
    chunk.write_opcode(OpCode::PUSH_VOID, 0);
    // No RET: execution would run past the end.

    let err = verify_program(&program(vec![function("no_ret", 0, chunk)]))
        .expect_err("falling off the end must be rejected");
    assert!(
        matches!(err.kind, VerifyErrorKind::FallsOffEnd { .. }),
        "unexpected error: {:?}",
        err.kind
    );
}
