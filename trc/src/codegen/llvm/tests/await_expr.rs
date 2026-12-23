//! `await` lowering: the operand's static type decides between the Future
//! protocol, Result unwrap/propagate, and identity (matching the VM).

use super::{
    compile_program_to_ir, compile_program_to_ir_compat,
};

/// `await Ok(v)` yields the payload, so the awaited value is usable as `T`.
#[test]
fn await_result_ok_unwraps_the_payload() {
    let source = r#"
        async fn unwrapOk(): Result<int, string> {
            let v: int = await Ok(7);
            return Ok(v + 1);
        }
        public fn main(): void {
            let r: Result<int, string> = unwrapOk();
            let x: int = r.unwrap();
        }
    "#;
    let ir = compile_program_to_ir(source).expect("compile await Ok");
    let f = &ir[ir.find("@unwrapOk(").expect("unwrapOk fn")..];
    let f = &f[..f.find("\n}").unwrap_or(f.len())];
    assert!(
        f.contains("q.ok") && f.contains("q.result"),
        "await Ok must unwrap through the shared `?` lowering:\n{}",
        f
    );
}

/// `await Err(e)` propagates like `?`: the Err Result is returned unchanged,
/// not raised as an exception a local `try` could intercept.
#[test]
fn await_result_err_propagates_the_result() {
    let source = r#"
        async fn propagate(): Result<int, string> {
            let v: int = await Err("bad");
            return Ok(v + 1);
        }
        public fn main(): void {
            let r: Result<int, string> = propagate();
        }
    "#;
    let ir = compile_program_to_ir(source).expect("compile await Err");
    let f = &ir[ir.find("@propagate(").expect("propagate fn")..];
    let f = &f[..f.find("\n}").unwrap_or(f.len())];
    let err_block = f.split("q.err:").nth(1).expect("q.err block");
    let err_block = err_block.split("\n\n").next().unwrap_or(err_block);
    assert!(
        err_block.contains("ret { i32, ptr }"),
        "await Err must return the Result unchanged:\n{}",
        f
    );
    assert!(
        !f.contains("__titrate_thrown"),
        "await Err must not raise an exception:\n{}",
        f
    );
}

/// A Future-typed operand dispatches to the `awaitResult()` protocol method.
#[test]
fn await_future_dispatches_to_await_result() {
    let source = r#"
        public class Future<T> {
            private T value;
            public fn init(v: T) {
                this.value = v;
            }
            public fn awaitResult(): T {
                return this.value;
            }
        }
        async fn poll(): int {
            let f: Future<int> = new Future<int>(5);
            return await f;
        }
        public fn main(): void {
            let v: int = poll();
        }
    "#;
    let ir = compile_program_to_ir(source).expect("compile await Future");
    let f = &ir[ir.find("@poll(").expect("poll fn")..];
    let f = &f[..f.find("\n}").unwrap_or(f.len())];
    assert!(
        f.contains("awaitResult"),
        "await Future must call awaitResult():\n{}",
        f
    );
}

/// Awaiting a non-Future, non-Result value is the identity. The analyzer
/// rejects such an operand, so compile the parsed AST directly (mirrors the
/// VM's total `await`).
#[test]
fn await_plain_value_is_identity() {
    let source = r#"
        async fn identity(): int {
            return await 42;
        }
        public fn main(): void {
            let v: int = identity();
        }
    "#;
    let ir = compile_program_to_ir_compat(source).expect("compile await identity");
    let f = &ir[ir.find("@identity(").expect("identity fn")..];
    let f = &f[..f.find("\n}").unwrap_or(f.len())];
    assert!(f.contains("ret i32 42"), "await 42 must be the identity:\n{}", f);
    assert!(
        !f.contains("awaitResult") && !f.contains("q.err"),
        "identity await must not dispatch or propagate:\n{}",
        f
    );
}
