// Pins the statement and expression forms the tree-walking interpreter still
// supports (it is retained for tests even though the VM is the main pipeline).

use super::{make_fn_decl, make_param, make_program, println_call};
use crate::ast::*;
use crate::interpreter::Interpreter;

fn int(n: i64) -> Expr {
    Expr::Literal(Literal::Int(n), Span::unknown())
}

fn string(s: &str) -> Expr {
    Expr::Literal(Literal::String(s.to_string()), Span::unknown())
}

fn ident(name: &str) -> Expr {
    Expr::Identifier(name.to_string(), Span::unknown())
}

fn var(name: &str, init: Expr, mutable: bool) -> Stmt {
    Stmt::VarDecl(VarDecl {
        name: name.to_string(),
        typ: None,
        init: Some(init),
        mutable,
        span: Span::unknown(),
    })
}

fn assign(name: &str, value: Expr) -> Stmt {
    Stmt::Expr(Expr::Assign(
        Box::new(ident(name)),
        Box::new(value),
        Span::unknown(),
    ))
}

fn binary(left: Expr, op: Operator, right: Expr) -> Expr {
    Expr::Binary(Box::new(left), op, Box::new(right), Span::unknown())
}

fn ok(value: Expr) -> Expr {
    Expr::Call(
        Box::new(ident("Ok")),
        vec![value],
        vec![],
        Span::unknown(),
    )
}

fn err(value: Expr) -> Expr {
    Expr::Call(
        Box::new(ident("Err")),
        vec![value],
        vec![],
        Span::unknown(),
    )
}

fn run(program: &Program) -> Vec<String> {
    let interp = Interpreter::new();
    interp.run(program).expect("program should run");
    let output = interp.output.borrow().clone();
    output
}

// ---- Do-while ----

#[test]
fn test_do_while_runs_body_then_checks_condition() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            var("x", int(0), true),
            Stmt::DoWhile(DoWhileStmt {
                body: vec![assign("x", binary(ident("x"), Operator::Add, int(1)))],
                condition: binary(ident("x"), Operator::Lt, int(3)),
                span: Span::unknown(),
            }),
            println_call(ident("x")),
        ],
    ))]);
    // Body runs for x = 1, 2, 3; the condition fails at 3, so x ends at 3.
    assert_eq!(run(&program), vec!["3".to_string()]);
}

#[test]
fn test_do_while_runs_body_at_least_once() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            var("x", int(0), true),
            Stmt::DoWhile(DoWhileStmt {
                body: vec![assign("x", binary(ident("x"), Operator::Add, int(1)))],
                condition: Expr::Literal(Literal::Bool(false), Span::unknown()),
                span: Span::unknown(),
            }),
            println_call(ident("x")),
        ],
    ))]);
    assert_eq!(run(&program), vec!["1".to_string()]);
}

// ---- While-let ----

#[test]
fn test_while_let_binds_ok_payload_then_breaks() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            var("r", ok(int(5)), true),
            Stmt::WhileLet(WhileLetStmt {
                var_name: "v".to_string(),
                expr: ident("r"),
                body: vec![println_call(ident("v")), Stmt::Break],
                span: Span::unknown(),
            }),
            println_call(string("after")),
        ],
    ))]);
    assert_eq!(run(&program), vec!["5".to_string(), "after".to_string()]);
}

#[test]
fn test_while_let_does_not_enter_on_err() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            var("r", err(string("x")), false),
            Stmt::WhileLet(WhileLetStmt {
                var_name: "v".to_string(),
                expr: ident("r"),
                body: vec![println_call(string("body"))],
                span: Span::unknown(),
            }),
            println_call(string("after")),
        ],
    ))]);
    assert_eq!(run(&program), vec!["after".to_string()]);
}

// ---- C-style for ----

#[test]
fn test_c_for_accumulates() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            var("sum", int(0), true),
            Stmt::CFor(CForStmt {
                init: Some(Box::new(var("i", int(0), true))),
                condition: Some(binary(ident("i"), Operator::Lt, int(3))),
                increment: Some(Expr::Assign(
                    Box::new(ident("i")),
                    Box::new(binary(ident("i"), Operator::Add, int(1))),
                    Span::unknown(),
                )),
                body: vec![assign("sum", binary(ident("sum"), Operator::Add, ident("i")))],
                span: Span::unknown(),
            }),
            println_call(ident("sum")),
        ],
    ))]);
    // 0 + 1 + 2
    assert_eq!(run(&program), vec!["3".to_string()]);
}

// ---- Switch: default fallthrough and constructor patterns ----

#[test]
fn test_switch_falls_through_to_default() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![Stmt::Switch(SwitchStmt {
            expr: int(7),
            cases: vec![Case {
                pattern: Pattern::Literal(Literal::Int(1)),
                body: vec![println_call(string("one"))],
            }],
            default: Some(vec![println_call(string("other"))]),
            span: Span::unknown(),
        })],
    ))]);
    assert_eq!(run(&program), vec!["other".to_string()]);
}

#[test]
fn test_switch_constructor_pattern_binds_ok_payload() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![Stmt::Switch(SwitchStmt {
            expr: ok(int(9)),
            cases: vec![Case {
                pattern: Pattern::Constructor {
                    name: "Ok".to_string(),
                    bindings: vec!["n".to_string()],
                },
                body: vec![println_call(ident("n"))],
            }],
            default: Some(vec![println_call(string("no"))]),
            span: Span::unknown(),
        })],
    ))]);
    assert_eq!(run(&program), vec!["9".to_string()]);
}

// ---- With (resource close) ----

#[test]
fn test_with_calls_close_after_body() {
    let program = make_program(vec![
        Declaration::Class(ClassDecl {
            name: "Res".to_string(),
            type_params: vec![],
            parent: None,
            ifaces: vec![],
            members: vec![ClassMember::Method(MethodDecl {
                access: Access::Public,
                name: "close".to_string(),
                type_params: vec![],
                params: vec![],
                return_type: None,
                body: vec![println_call(string("closed"))],
                where_clause: vec![],
                span: Span::unknown(),
            })],
            span: Span::unknown(),
        }),
        Declaration::Function(make_fn_decl(
            "main",
            vec![],
            vec![Stmt::With(WithStmt {
                resource_expr: Expr::New(Type::simple("Res"), vec![], Span::unknown()),
                var_name: Some("r".to_string()),
                var_type: None,
                body: vec![println_call(string("body"))],
                span: Span::unknown(),
            })],
        )),
    ]);
    assert_eq!(
        run(&program),
        vec!["body".to_string(), "closed".to_string()]
    );
}

// ---- Throw / try-catch ----

#[test]
fn test_try_catch_catches_throw() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![Stmt::TryCatch {
            try_block: vec![Stmt::Throw(string("boom"), Span::unknown())],
            catch_var: "e".to_string(),
            catch_var_type: None,
            catch_block: vec![println_call(ident("e"))],
            span: Span::unknown(),
        }],
    ))]);
    assert_eq!(run(&program), vec!["boom".to_string()]);
}

#[test]
fn test_try_catch_catches_err_result_statement() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![Stmt::TryCatch {
            try_block: vec![Stmt::Expr(err(string("bad")))],
            catch_var: "e".to_string(),
            catch_var_type: None,
            catch_block: vec![println_call(ident("e"))],
            span: Span::unknown(),
        }],
    ))]);
    assert_eq!(run(&program), vec!["bad".to_string()]);
}

// ---- Ternary ----

#[test]
fn test_ternary_selects_branch() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            println_call(Expr::Ternary {
                condition: Box::new(Expr::Literal(Literal::Bool(true), Span::unknown())),
                then_expr: Box::new(int(1)),
                else_expr: Box::new(int(2)),
                span: Span::unknown(),
            }),
            println_call(Expr::Ternary {
                condition: Box::new(Expr::Literal(Literal::Bool(false), Span::unknown())),
                then_expr: Box::new(int(1)),
                else_expr: Box::new(int(2)),
                span: Span::unknown(),
            }),
        ],
    ))]);
    assert_eq!(run(&program), vec!["1".to_string(), "2".to_string()]);
}

// ---- Range expressions (Tuple-backed) ----

#[test]
fn test_range_member_access() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            // Range is a tuple [start, end, inclusive].
            println_call(Expr::MemberAccess(
                Box::new(Expr::Range(Box::new(int(1)), Box::new(int(5)), Span::unknown())),
                "1".to_string(),
                Span::unknown(),
            )),
            println_call(Expr::MemberAccess(
                Box::new(Expr::RangeInclusive(
                    Box::new(int(1)),
                    Box::new(int(5)),
                    Span::unknown(),
                )),
                "2".to_string(),
                Span::unknown(),
            )),
        ],
    ))]);
    assert_eq!(run(&program), vec!["5".to_string(), "true".to_string()]);
}

// ---- `is` type test ----

#[test]
fn test_is_type_test() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            // Integer literals evaluate to Value::Long.
            println_call(Expr::Is(Box::new(int(1)), Type::simple("long"), Span::unknown())),
            println_call(Expr::Is(Box::new(string("s")), Type::simple("string"), Span::unknown())),
            println_call(Expr::Is(Box::new(int(1)), Type::simple("string"), Span::unknown())),
        ],
    ))]);
    assert_eq!(
        run(&program),
        vec!["true".to_string(), "true".to_string(), "false".to_string()]
    );
}

// ---- Tuple numeric member access ----

#[test]
fn test_tuple_numeric_member_access() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            var("t", Expr::Tuple(vec![int(10), int(20)], Span::unknown()), false),
            println_call(Expr::MemberAccess(
                Box::new(ident("t")),
                "1".to_string(),
                Span::unknown(),
            )),
        ],
    ))]);
    assert_eq!(run(&program), vec!["20".to_string()]);
}

// ---- Enum instance members, array indexing and index assignment ----

#[test]
fn test_enum_fields_index_read_and_assign() {
    let program = make_program(vec![
        Declaration::Enum(EnumDecl {
            name: "Pair".to_string(),
            type_params: vec![],
            variants: vec![Variant {
                name: "Two".to_string(),
                fields: vec![make_param("a", "long"), make_param("b", "long")],
            }],
            span: Span::unknown(),
        }),
        Declaration::Function(make_fn_decl(
            "main",
            vec![],
            vec![
                var(
                    "m",
                    Expr::Call(
                        Box::new(ident("Two")),
                        vec![int(1), int(2)],
                        vec![],
                        Span::unknown(),
                    ),
                    false,
                ),
                // m.fields is a Value::Array; index it.
                println_call(Expr::Index(
                    Box::new(Expr::MemberAccess(
                        Box::new(ident("m")),
                        "fields".to_string(),
                        Span::unknown(),
                    )),
                    Box::new(int(0)),
                    Span::unknown(),
                )),
                // Copy the array into a variable, then index-assign into it.
                var(
                    "arr",
                    Expr::MemberAccess(
                        Box::new(ident("m")),
                        "fields".to_string(),
                        Span::unknown(),
                    ),
                    true,
                ),
                Stmt::Expr(Expr::Assign(
                    Box::new(Expr::Index(
                        Box::new(ident("arr")),
                        Box::new(int(0)),
                        Span::unknown(),
                    )),
                    Box::new(int(99)),
                    Span::unknown(),
                )),
                println_call(Expr::Index(
                    Box::new(ident("arr")),
                    Box::new(int(0)),
                    Span::unknown(),
                )),
                // Array length member.
                println_call(Expr::MemberAccess(
                    Box::new(ident("arr")),
                    "length".to_string(),
                    Span::unknown(),
                )),
            ],
        )),
    ]);
    assert_eq!(
        run(&program),
        vec!["1".to_string(), "99".to_string(), "2".to_string()]
    );
}

// ---- Static call to a user class method ----

#[test]
fn test_static_call_user_class_method() {
    let program = make_program(vec![
        Declaration::Class(ClassDecl {
            name: "Calc".to_string(),
            type_params: vec![],
            parent: None,
            ifaces: vec![],
            members: vec![ClassMember::Method(MethodDecl {
                access: Access::Public,
                name: "twice".to_string(),
                type_params: vec![],
                params: vec![make_param("n", "long")],
                return_type: Some(Type::simple("long")),
                body: vec![Stmt::Return(Some(binary(
                    ident("n"),
                    Operator::Mul,
                    int(2),
                )))],
                where_clause: vec![],
                span: Span::unknown(),
            })],
            span: Span::unknown(),
        }),
        Declaration::Function(make_fn_decl(
            "main",
            vec![],
            vec![println_call(Expr::StaticCall {
                class_name: "Calc".to_string(),
                method: "twice".to_string(),
                args: vec![int(21)],
                span: Span::unknown(),
            })],
        )),
    ]);
    assert_eq!(run(&program), vec!["42".to_string()]);
}

// ---- Await ----

#[test]
fn test_await_unwraps_result() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![println_call(Expr::Await(
            Box::new(ok(int(7))),
            Span::unknown(),
        ))],
    ))]);
    assert_eq!(run(&program), vec!["7".to_string()]);
}

// ---- Region block ----

#[test]
fn test_region_block_yields_return_value() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![println_call(Expr::RegionBlock(
            vec![Stmt::Return(Some(int(42)))],
            Span::unknown(),
        ))],
    ))]);
    assert_eq!(run(&program), vec!["42".to_string()]);
}

// ---- Owned box / region alloc / references ----

#[test]
fn test_owned_box_and_deref() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            var(
                "o",
                Expr::OwnedBox(Type::simple("long"), Box::new(int(5)), Span::unknown()),
                false,
            ),
            println_call(Expr::OwnedDeref(Box::new(ident("o")), Span::unknown())),
        ],
    ))]);
    assert_eq!(run(&program), vec!["5".to_string()]);
}

#[test]
fn test_region_alloc_and_deref() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![println_call(Expr::OwnedDeref(
            Box::new(Expr::RegionAlloc(
                Type::simple("long"),
                Box::new(int(7)),
                Span::unknown(),
            )),
            Span::unknown(),
        ))],
    ))]);
    assert_eq!(run(&program), vec!["7".to_string()]);
}

#[test]
fn test_ref_expr_and_deref() {
    let program = make_program(vec![Declaration::Function(make_fn_decl(
        "main",
        vec![],
        vec![
            var("x", int(3), false),
            println_call(Expr::OwnedDeref(
                Box::new(Expr::RefExpr(
                    Box::new(ident("x")),
                    RefKind::Immutable,
                    Span::unknown(),
                )),
                Span::unknown(),
            )),
        ],
    ))]);
    assert_eq!(run(&program), vec!["3".to_string()]);
}
