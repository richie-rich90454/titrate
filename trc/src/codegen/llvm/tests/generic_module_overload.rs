// Generic overload selection across modules.
//
// Two modules may export the same generic name with the same arity but
// different return types (`Algorithms.shuffle: ArrayList<T>` vs
// `Random.shuffle: void`). The backend stores generics by bare name, so the
// call site has to disambiguate: a typed local initializer selects the
// candidate whose return type matches, and an explicit `Module.fn` qualifier
// stays exact.

use super::super::{GlobalVar, LlvmBackend};
use crate::analyzer;
use crate::ast::{Declaration, Type};
use crate::lexer;
use crate::parser;
use inkwell::context::Context;

/// Compile a program keeping the raw AST when the strict analyzer rejects it
/// (the multi-module stdlib corpus is compiled with `--compat`).
fn compile_compat(source: &str) -> String {
    let tokens = lexer::tokenize(source).expect("tokenize");
    let ast = parser::parse(tokens).expect("parse");
    let typed = analyzer::analyze(&ast).unwrap_or(ast);
    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "test");
    backend.declare_natives();
    for decl in &typed.declarations {
        if let Declaration::Function(f) = decl {
            if f.type_params.is_empty() {
                backend.function_decls.insert(f.name.clone(), f.clone());
            } else {
                backend
                    .generic_fn_decls
                    .entry(f.name.clone())
                    .or_default()
                    .push(f.clone());
            }
        }
    }
    for decl in &typed.declarations {
        if let Declaration::Function(f) = decl {
            if f.name != "main" && f.type_params.is_empty() {
                backend.compile_function(f).expect("compile module function");
            }
        }
    }
    let main = typed
        .declarations
        .iter()
        .find_map(|d| match d {
            Declaration::Function(f) if f.name == "main" => Some(f),
            _ => None,
        })
        .expect("main");
    backend.compile_main(main).expect("compile main");
    backend.module.print_to_string().to_string()
}

fn main_body(ir: &str) -> &str {
    let start = ir.find("define i32 @main(").expect("main");
    let rest = &ir[start..];
    let end = rest.find("\n}").unwrap_or(rest.len());
    &rest[..end]
}

/// A typed local initializer selects the generic whose declared return type
/// matches it, not whichever same-name generic was registered first.
#[test]
fn typed_local_selects_generic_with_matching_return_type() {
    let ir = compile_compat(
        r#"
        public fn pick<T>(x: T): string { return "s"; }
        public fn pick<T>(x: T): int { return 1; }
        public fn main(): void {
            let s: string = pick<int>(5);
            let n: int = pick<int>(6);
        }
        "#,
    );
    let main = main_body(&ir);
    assert!(
        main.contains("call { i64, ptr } @pick__int_g0_a1"),
        "string-typed local must call the string-returning pick:\n{}",
        main
    );
    assert!(
        main.contains("call i32 @pick__int_g1_a1"),
        "int-typed local must call the int-returning pick:\n{}",
        main
    );
}

/// An explicit `Module.fn` qualifier wins over the type expected at the call
/// site: `Beta.pick` stays Beta even when assigned to a `string` local.
#[test]
fn module_qualified_call_stays_exact() {
    let context = Context::create();
    let source = r#"
        public fn pick<T>(x: T): string { let probe = _alpha; return "s"; }
        public fn pick<T>(x: T): int { let probe = _beta; return 1; }
        public fn main(): void { let s: string = Beta.pick<int>(5); }
    "#;
    let tokens = lexer::tokenize(source).expect("tokenize");
    let ast = parser::parse(tokens).expect("parse");
    let typed = analyzer::analyze(&ast).unwrap_or(ast);

    let mut backend = LlvmBackend::new(&context, "test");
    backend.declare_natives();
    backend.current_module = Some("\0program".to_string());
    backend.module_imports.insert(
        "\0program".to_string(),
        vec![
            "tt::alpha::Alpha".to_string(),
            "tt::beta::Beta".to_string(),
        ],
    );

    // Module-level globals identify the module each generic belongs to.
    let i32_ty = context.i32_type();
    for (module, name) in [
        ("tt::alpha::Alpha", "_alpha"),
        ("tt::beta::Beta", "_beta"),
    ] {
        let global = backend.module.add_global(i32_ty, None, name);
        global.set_initializer(&i32_ty.const_zero());
        backend.globals.insert(
            name.to_string(),
            GlobalVar {
                ptr: global.as_pointer_value(),
                ty: i32_ty.into(),
                titrate_ty: Type::simple("int"),
                init: None,
            },
        );
        backend.global_scopes.insert(
            module.to_string(),
            std::collections::HashMap::from([(name.to_string(), name.to_string())]),
        );
    }

    let mut main_decl = None;
    for decl in &typed.declarations {
        if let Declaration::Function(f) = decl {
            if f.type_params.is_empty() {
                backend.function_decls.insert(f.name.clone(), f.clone());
                if f.name == "main" {
                    main_decl = Some(f.clone());
                }
            } else {
                backend
                    .generic_fn_decls
                    .entry(f.name.clone())
                    .or_default()
                    .push(f.clone());
            }
        }
    }
    backend
        .compile_main(&main_decl.expect("main"))
        .expect("compile main");
    let ir = backend.module.print_to_string().to_string();
    let main = main_body(&ir);
    assert!(
        main.contains("call i32 @pick__int_g1_a1"),
        "Module-qualified call must stay exact:\n{}",
        main
    );
    assert!(
        !main.contains("@pick__int_g0_a1"),
        "Module-qualified call must not fall back to the other module:\n{}",
        main
    );
}
