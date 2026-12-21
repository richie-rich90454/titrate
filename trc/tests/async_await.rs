//! Async/await runtime model tests on the bytecode VM.
//!
//! The VM's `await` lowering dispatches to `awaitResult()` when the operand is
//! a Future instance, and otherwise keeps the original Result lowering
//! (unwrap Ok, propagate Err like `?`). Async functions run eagerly: there is
//! no suspension, so a pending future is driven to completion by its await.

use std::path::PathBuf;
use trc::bytecode;
use trc::lexer;
use trc::parser;

fn run_source(source: &str) -> Result<Vec<String>, String> {
    let tokens = lexer::tokenize(source).map_err(|e| format!("tokenize: {}", e))?;
    let ast = parser::parse(tokens).map_err(|e| format!("parse: {}", e))?;
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler.compile(&ast)?;
    let mut vm = bytecode::Vm::new();
    vm.load_program(compiled);
    vm.run()?;
    Ok(vm.output)
}

fn run_source_with_modules(source: &str, root_dir: &str) -> Result<Vec<String>, String> {
    let tokens = lexer::tokenize(source).map_err(|e| format!("tokenize: {}", e))?;
    let ast = parser::parse(tokens).map_err(|e| format!("parse: {}", e))?;
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler.compile_with_modules(&ast, &PathBuf::from(root_dir))?;
    let mut vm = bytecode::Vm::new();
    vm.set_working_dir(PathBuf::from(root_dir));
    vm.load_program(compiled);
    vm.run()?;
    Ok(vm.output)
}

fn joined(output: &[String]) -> String {
    output.join("\n").replace("\r\n", "\n")
}

#[test]
fn await_on_completed_future_yields_value() {
    let src = r#"
class Future {
    public int value;
    public bool done;
    public string error;
    public fn init(v: int) {
        this.value = v;
        this.done = true;
        this.error = null;
    }
    public fn awaitResult(): int {
        if (this.error != null) { throw this.error; }
        return this.value;
    }
}
async fn get(): int {
    let f: Future = new Future(42);
    return await f;
}
public fn main(): void {
    io::println(Integer.toString(get()));
}
"#;
    let output = run_source(src).expect("await on a completed future should run");
    assert_eq!(joined(&output), "42");
}

#[test]
fn await_propagates_future_error() {
    let src = r#"
class Future {
    public int value;
    public bool done;
    public string error;
    public fn init(err: string) {
        this.value = 0;
        this.done = true;
        this.error = err;
    }
    public fn awaitResult(): int {
        throw this.error;
    }
}
async fn get(): int {
    let f: Future = new Future("boom");
    return await f;
}
public fn main(): void {
    try {
        get();
    } catch (e: string) {
        io::println("caught " + e);
    }
}
"#;
    let output = run_source(src).expect("await on a failed future should throw");
    assert_eq!(joined(&output), "caught boom");
}

#[test]
fn await_runs_pending_task_to_completion() {
    let src = r#"
class Future {
    public int value;
    public bool done;
    public string error;
    public fn(): int task;
    public fn init(t: fn(): int) {
        this.task = t;
        this.done = false;
        this.error = null;
        this.value = 0;
    }
    public fn awaitResult(): int {
        if (!this.done) {
            let t: fn(): int = this.task;
            this.value = t();
            this.done = true;
        }
        return this.value;
    }
}
async fn compute(): int {
    var runs: int = 0;
    let f: Future = new Future(fn(): int { runs = runs + 1; return 7; });
    let v: int = await f;
    io::println(Integer.toString(runs));
    return v;
}
public fn main(): void {
    io::println(Integer.toString(compute()));
}
"#;
    let output = run_source(src).expect("await should drive a pending task");
    assert_eq!(joined(&output), "1\n7");
}

#[test]
fn await_on_result_keeps_propagation_semantics() {
    let src = r#"
async fn unwrapOk(): int {
    return await Ok(5);
}
async fn propagateErr(): Result<int, string> {
    let x: int = await Err("bad");
    return Ok(x);
}
public fn main(): void {
    io::println(Integer.toString(unwrapOk()));
    switch (propagateErr()) {
        case Ok(v) => io::println("ok " + Integer.toString(v));
        case Err(e) => io::println("err " + e);
    }
}
"#;
    let output = run_source(src).expect("await on Result should keep `?` semantics");
    assert_eq!(joined(&output), "5\nerr bad");
}

#[test]
fn lib_future_supports_completed_failed_spawn_and_run_all() {
    let src = r#"
import tt::async::Future;
import tt::util::ArrayList;

async fn make(x: int): Future<int> {
    return Future.completed<int>(x * 2);
}

async fn awaitCompleted(): int {
    let f: Future<int> = Future.completed<int>(5);
    return await f;
}

async fn awaitPending(): int {
    let f: Future<int> = Future.spawn<int>(fn(): int { return 9; });
    return await f;
}

public fn main(): void {
    io::println(Integer.toString(make(21).awaitResult()));
    io::println(Integer.toString(awaitCompleted()));
    io::println(Integer.toString(awaitPending()));

    let bad: Future<int> = Future.failed<int>("boom");
    try {
        bad.awaitResult();
    } catch (e: string) {
        io::println("caught " + e);
    }

    let futures: ArrayList<Future<int>> = new ArrayList<Future<int>>();
    futures.add(Future.completed<int>(1));
    futures.add(Future.spawn<int>(fn(): int { return 2; }));
    let values: ArrayList<int> = Future.runAll<int>(futures);
    io::println(Integer.toString(values.get(0) + values.get(1)));
}
"#;
    let output = run_source_with_modules(src, "..").expect("tt::async::Future should run");
    assert_eq!(joined(&output), "42\n5\n9\ncaught boom\n3");
}

#[test]
fn await_is_identity_on_plain_value() {
    // The await lowering is total: a non-Future, non-Result value passes
    // through unchanged. This is what makes awaiting an eager async fn work.
    let src = r#"
async fn plain(): int {
    return await 7;
}
public fn main(): void {
    io::println(Integer.toString(plain()));
}
"#;
    let output = run_source(src).expect("await on a plain value should be identity");
    assert_eq!(joined(&output), "7");
}

#[test]
fn spawn_is_lazy_and_await_is_idempotent() {
    // A spawned task runs only when the future is awaited, and only once.
    let src = r#"
import tt::async::Future;

async fn demo(): void {
    var runs: int = 0;
    let f: Future<int> = Future.spawn<int>(fn(): int { runs = runs + 1; return 5; });
    io::println("before " + Integer.toString(runs));
    io::println("value " + Integer.toString(await f));
    io::println("after " + Integer.toString(runs));
    io::println("again " + Integer.toString(await f));
    io::println("runs " + Integer.toString(runs));
}

public fn main(): void {
    demo();
}
"#;
    let output = run_source_with_modules(src, "..").expect("lazy spawn should run");
    assert_eq!(joined(&output), "before 0\nvalue 5\nafter 1\nagain 5\nruns 1");
}

#[test]
fn nested_awaits_inside_a_task() {
    // A task may itself await another future before completing.
    let src = r#"
import tt::async::Future;

async fn outer(): int {
    let inner: Future<int> = Future.spawn<int>(fn(): int { return 2; });
    let scaled: Future<int> = Future.spawn<int>(fn(): int {
        let v: int = await inner;
        return v * 10;
    });
    return await scaled;
}

public fn main(): void {
    io::println(Integer.toString(outer()));
}
"#;
    let output = run_source_with_modules(src, "..").expect("nested awaits should run");
    assert_eq!(joined(&output), "20");
}

#[test]
fn task_error_propagates_through_await() {
    // A throwing task is captured as the future's error, which await rethrows.
    let src = r#"
import tt::async::Future;

async fn failing(): int {
    let f: Future<int> = Future.spawn<int>(fn(): int { throw "task boom"; });
    return await f;
}

public fn main(): void {
    try {
        failing();
    } catch (e: string) {
        io::println("caught " + e);
    }
}
"#;
    let output = run_source_with_modules(src, "..").expect("task error should propagate");
    assert_eq!(joined(&output), "caught task boom");
}

#[test]
fn run_all_preserves_order_and_runs_tasks_in_order() {
    // runAll awaits futures left-to-right: side effects happen in list order,
    // and the result list mirrors the input order.
    let src = r#"
import tt::async::Future;
import tt::util::ArrayList;

public fn main(): void {
    var trace: string = "";
    let futures: ArrayList<Future<int>> = new ArrayList<Future<int>>();
    futures.add(Future.spawn<int>(fn(): int { trace = trace + "a"; return 1; }));
    futures.add(Future.spawn<int>(fn(): int { trace = trace + "b"; return 2; }));
    futures.add(Future.spawn<int>(fn(): int { trace = trace + "c"; return 3; }));

    let values: ArrayList<int> = Future.runAll<int>(futures);
    io::println(trace);
    io::println(Integer.toString(values.get(0)) + Integer.toString(values.get(1)) + Integer.toString(values.get(2)));
}
"#;
    let output = run_source_with_modules(src, "..").expect("runAll should run in order");
    assert_eq!(joined(&output), "abc\n123");
}

#[test]
fn awaiting_pending_future_without_task_throws() {
    let src = r#"
import tt::async::Future;

async fn wait(): int {
    let f: Future<int> = new Future<int>();
    return await f;
}

public fn main(): void {
    try {
        wait();
    } catch (e: string) {
        io::println("caught " + e);
    }
}
"#;
    let output = run_source_with_modules(src, "..").expect("awaiting a taskless future should throw");
    assert_eq!(joined(&output), "caught await: future is pending and has no task to run");
}
