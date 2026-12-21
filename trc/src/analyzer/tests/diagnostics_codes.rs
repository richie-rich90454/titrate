//! End-to-end checks that representative analyzer errors keep both their
//! message text and their stable `E2xxx` code (see `trc/src/errors.rs`).

use super::program_with;
use super::super::{analyze, analyze_with_mode_and_warnings, ExhaustiveMode};
use crate::ast::*;
use crate::errors;

fn fn_decl(name: &str, params: Vec<Param>, ret: Option<Type>, body: Block) -> Declaration {
    Declaration::Function(FnDecl {
        access: Access::Public,
        name: name.to_string(),
        type_params: vec![],
        params,
        return_type: ret,
        body,
        sugar: false,
        is_async: false,
        where_clause: vec![],
        span: Span::unknown(),
    })
}

fn main_with(body: Block) -> Program {
    program_with(fn_decl("main", vec![], Some(Type::simple("void")), body))
}

fn program(decls: Vec<Declaration>) -> Program {
    Program { imports: vec![], declarations: decls }
}

fn enum_decl(name: &str, variants: &[&str]) -> Declaration {
    Declaration::Enum(EnumDecl {
        name: name.to_string(),
        type_params: vec![],
        variants: variants
            .iter()
            .map(|v| Variant { name: v.to_string(), fields: vec![] })
            .collect(),
        span: Span::unknown(),
    })
}

fn errors_of(prog: &Program) -> Vec<String> {
    analyze(prog).expect_err("expected analysis to fail")
}

fn assert_err_code(errs: &[String], needle: &str, code: &str) {
    let err = errs
        .iter()
        .find(|e| e.contains(needle))
        .unwrap_or_else(|| panic!("no error containing {:?}; got {:?}", needle, errs));
    assert_eq!(errors::classify_semantic_error(err), code, "wrong code for: {}", err);
}

fn int_param(name: &str) -> Param {
    Param { name: name.to_string(), typ: Type::simple("int") }
}

fn var_decl(name: &str, typ: &str, init: Option<Expr>, mutable: bool) -> Stmt {
    Stmt::VarDecl(VarDecl {
        name: name.to_string(),
        typ: Some(Type::simple(typ)),
        init,
        mutable,
        span: Span::unknown(),
    })
}

#[test]
fn e2000_undeclared_identifier() {
    let prog = main_with(vec![Stmt::Expr(Expr::Identifier("missing".to_string(), Span::unknown()))]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "undeclared identifier: 'missing'", errors::SEM_UNDECLARED_IDENTIFIER);
}

#[test]
fn e2000_undeclared_identifier_in_assignment() {
    let prog = main_with(vec![Stmt::Expr(Expr::Assign(
        Box::new(Expr::Identifier("ghost".to_string(), Span::unknown())),
        Box::new(Expr::Literal(Literal::Int(1), Span::unknown())),
        Span::unknown(),
    ))]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "undeclared identifier in assignment: 'ghost'", errors::SEM_UNDECLARED_IDENTIFIER);
}

#[test]
fn e2002_duplicate_declaration() {
    let prog = program(vec![
        fn_decl("twice", vec![], Some(Type::simple("void")), vec![]),
        fn_decl("twice", vec![], Some(Type::simple("void")), vec![]),
    ]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "duplicate declaration: 'twice'", errors::SEM_DUPLICATE_DECLARATION);
}

#[test]
fn e2003_type_mismatch_in_variable() {
    let prog = main_with(vec![var_decl(
        "x",
        "int",
        Some(Expr::Literal(Literal::String("hi".to_string()), Span::unknown())),
        false,
    )]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "type mismatch in variable 'x': cannot assign string to int", errors::SEM_TYPE_MISMATCH);
}

#[test]
fn e2004_return_type_mismatch() {
    let prog = program(vec![fn_decl(
        "f",
        vec![],
        Some(Type::simple("int")),
        vec![Stmt::Return(Some(Expr::Literal(Literal::String("no".to_string()), Span::unknown())))],
    )]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "return type mismatch in function 'f': expected int, found string", errors::SEM_RETURN_TYPE_MISMATCH);
}

#[test]
fn e2005_missing_return() {
    let prog = program(vec![fn_decl("f", vec![], Some(Type::simple("int")), vec![])]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "function 'f' is missing a return statement", errors::SEM_MISSING_RETURN);
}

#[test]
fn e2006_condition_not_bool() {
    let prog = main_with(vec![Stmt::If(IfStmt {
        condition: Expr::Literal(Literal::Int(1), Span::unknown()),
        then_branch: vec![],
        else_branch: None,
        span: Span::unknown(),
    })]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "if condition must be bool, found int", errors::SEM_CONDITION_NOT_BOOL);
}

#[test]
fn e2009_not_an_enum_variant() {
    let prog = program(vec![
        enum_decl("Color", &["Red", "Green"]),
        fn_decl(
            "main",
            vec![Param { name: "c".to_string(), typ: Type::simple("Color") }],
            Some(Type::simple("void")),
            vec![Stmt::Switch(SwitchStmt {
                expr: Expr::Identifier("c".to_string(), Span::unknown()),
                cases: vec![Case {
                    pattern: Pattern::Constructor { name: "c".to_string(), bindings: vec![] },
                    body: vec![],
                }],
                default: Some(vec![]),
                span: Span::unknown(),
            })],
        ),
    ]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "'c' is not an enum variant", errors::SEM_NOT_AN_ENUM_VARIANT);
}

#[test]
fn e2010_variant_not_in_enum() {
    let prog = program(vec![
        enum_decl("Color", &["Red"]),
        enum_decl("Shape", &["Circle"]),
        fn_decl(
            "main",
            vec![Param { name: "c".to_string(), typ: Type::simple("Color") }],
            Some(Type::simple("void")),
            vec![Stmt::Switch(SwitchStmt {
                expr: Expr::Identifier("c".to_string(), Span::unknown()),
                cases: vec![Case {
                    pattern: Pattern::Constructor { name: "Circle".to_string(), bindings: vec![] },
                    body: vec![],
                }],
                default: Some(vec![]),
                span: Span::unknown(),
            })],
        ),
    ]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "variant 'Circle' does not belong to enum 'Color'", errors::SEM_VARIANT_NOT_IN_ENUM);
}

#[test]
fn e2011_tuple_arity_mismatch() {
    let prog = main_with(vec![Stmt::TupleDestructure {
        names: vec!["a".to_string()],
        expr: Expr::Tuple(
            vec![
                Expr::Literal(Literal::Int(1), Span::unknown()),
                Expr::Literal(Literal::Int(2), Span::unknown()),
            ],
            Span::unknown(),
        ),
        mutable: false,
        span: Span::unknown(),
    }]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "tuple destructuring expects 2 elements, found 1", errors::SEM_TUPLE_ARITY_MISMATCH);
}

#[test]
fn e2012_tuple_not_tuple_type() {
    let prog = main_with(vec![Stmt::TupleDestructure {
        names: vec!["a".to_string()],
        expr: Expr::Literal(Literal::Int(5), Span::unknown()),
        mutable: false,
        span: Span::unknown(),
    }]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "tuple destructuring requires a tuple type, found int", errors::SEM_TUPLE_NOT_TUPLE_TYPE);
}

#[test]
fn e2016_non_exhaustive_match() {
    let prog = program(vec![
        enum_decl("Color", &["Red", "Green"]),
        fn_decl(
            "main",
            vec![Param { name: "c".to_string(), typ: Type::simple("Color") }],
            Some(Type::simple("void")),
            vec![Stmt::Switch(SwitchStmt {
                expr: Expr::Identifier("c".to_string(), Span::unknown()),
                cases: vec![Case {
                    pattern: Pattern::Constructor { name: "Red".to_string(), bindings: vec![] },
                    body: vec![],
                }],
                default: None,
                span: Span::unknown(),
            })],
        ),
    ]);
    let errs = analyze_with_mode_and_warnings(&prog, ExhaustiveMode::Error)
        .expect_err("expected non-exhaustive match to be an error");
    assert_err_code(&errs, "non-exhaustive pattern match: missing variant Green", errors::SEM_NON_EXHAUSTIVE_MATCH);
}

#[test]
fn e2018_argument_count() {
    let prog = program(vec![
        fn_decl(
            "add",
            vec![int_param("a"), int_param("b")],
            Some(Type::simple("int")),
            vec![Stmt::Return(Some(Expr::Identifier("a".to_string(), Span::unknown())))],
        ),
        fn_decl(
            "main",
            vec![],
            Some(Type::simple("void")),
            vec![Stmt::Expr(Expr::Call(
                Box::new(Expr::Identifier("add".to_string(), Span::unknown())),
                vec![Expr::Literal(Literal::Int(1), Span::unknown())],
                vec![],
                Span::unknown(),
            ))],
        ),
    ]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "function 'add' expects 2 arguments, found 1", errors::SEM_ARGUMENT_COUNT);
}

#[test]
fn e2019_invalid_operator_operands() {
    let prog = main_with(vec![Stmt::Expr(Expr::Binary(
        Box::new(Expr::Literal(Literal::Bool(true), Span::unknown())),
        Operator::Add,
        Box::new(Expr::Literal(Literal::Int(1), Span::unknown())),
        Span::unknown(),
    ))]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "operator + cannot be applied to bool and int", errors::SEM_INVALID_OPERANDS);
}

#[test]
fn e2020_invalid_unary_operand() {
    let prog = main_with(vec![Stmt::Expr(Expr::Unary(
        UnOp::Neg,
        Box::new(Expr::Literal(Literal::String("s".to_string()), Span::unknown())),
        Span::unknown(),
    ))]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "unary - requires numeric operand, found string", errors::SEM_INVALID_UNARY_OPERAND);
}

#[test]
fn e2021_undeclared_type() {
    let prog = main_with(vec![Stmt::Expr(Expr::New(Type::simple("Widget"), vec![], Span::unknown()))]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "undeclared type: 'Widget'", errors::SEM_UNDECLARED_TYPE);
}

#[test]
fn e2022_variable_is_not_a_type() {
    let prog = main_with(vec![
        var_decl("x", "int", Some(Expr::Literal(Literal::Int(1), Span::unknown())), false),
        Stmt::Expr(Expr::New(Type::simple("x"), vec![], Span::unknown())),
    ]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "'x' is a variable, not a type", errors::SEM_NOT_A_TYPE);
}

#[test]
fn e2025_error_propagation_outside_result() {
    let prog = program(vec![fn_decl(
        "f",
        vec![],
        Some(Type::simple("int")),
        vec![Stmt::Expr(Expr::ErrorPropagation(
            Box::new(Expr::Literal(Literal::Int(1), Span::unknown())),
            Span::unknown(),
        ))],
    )]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "? operator can only be used in functions returning Result", errors::SEM_INVALID_ERROR_PROPAGATION);
}

#[test]
fn e2027_invalid_cast() {
    let prog = main_with(vec![Stmt::Expr(Expr::Cast(
        Box::new(Expr::Literal(Literal::String("s".to_string()), Span::unknown())),
        Type::simple("int"),
        Span::unknown(),
    ))]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "cannot cast from string to int", errors::SEM_INVALID_CAST);
}

#[test]
fn e2029_assign_to_immutable() {
    let prog = main_with(vec![
        var_decl("x", "int", Some(Expr::Literal(Literal::Int(1), Span::unknown())), false),
        Stmt::Expr(Expr::Assign(
            Box::new(Expr::Identifier("x".to_string(), Span::unknown())),
            Box::new(Expr::Literal(Literal::Int(2), Span::unknown())),
            Span::unknown(),
        )),
    ]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "cannot assign to immutable variable: 'x'", errors::SEM_ASSIGN_TO_IMMUTABLE);
}

#[test]
fn e2032_closure_return_mismatch() {
    let prog = main_with(vec![Stmt::Expr(Expr::Closure {
        params: vec![],
        return_type: Type::simple("int"),
        body: vec![],
        expr: Some(Box::new(Expr::Literal(Literal::String("s".to_string()), Span::unknown()))),
        captured_vars: vec![],
        span: Span::unknown(),
    })]);
    let errs = errors_of(&prog);
    assert_err_code(&errs, "closure return type mismatch: expected int, found string", errors::SEM_CLOSURE_RETURN_MISMATCH);
}
