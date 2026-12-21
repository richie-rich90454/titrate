//! Integration tests for isolated tasks and channels.
//!
//! Tasks run in their own VM on their own OS thread, sharing only immutable
//! program code. These tests prove real concurrency (wall clock, not just
//! ordering), cross-task channel communication, and the Send-only boundary.

use std::path::PathBuf;
use std::time::Instant;

use trc::bytecode;
use trc::lexer;
use trc::parser;

fn run(src: &str) -> Result<(String, std::time::Duration), String> {
    let tokens = lexer::tokenize(src).map_err(|e| e.to_string())?;
    let ast = parser::parse(tokens).map_err(|e| e.to_string())?;
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler.compile(&ast)?;
    let mut vm = bytecode::Vm::new();
    vm.set_working_dir(PathBuf::from("."));
    vm.load_program(compiled);
    let started = Instant::now();
    vm.run()?;
    Ok((vm.output.join("\n"), started.elapsed()))
}

#[test]
fn two_tasks_sleep_concurrently() {
    // Each task sleeps 300ms. Sequential execution needs >=600ms; concurrent
    // execution finishes in roughly 300ms.
    let source = r#"
public fn nap(): void {
    Thread_sleep(300);
}

public fn main(): void {
    let a: long = Task_spawn(nap);
    let b: long = Task_spawn(nap);
    Task_join(a);
    Task_join(b);
}
"#;
    let (_, elapsed) = run(source).expect("concurrent tasks should succeed");
    assert!(
        elapsed.as_millis() < 550,
        "two 300ms tasks took {:?}; they did not run concurrently",
        elapsed
    );
}

#[test]
fn channel_send_receive_across_tasks() {
    let source = r#"
public fn producer(ch: long): void {
    Channel_send(ch, "hello");
    Channel_send(ch, 42);
}

public fn main(): void {
    let ch: long = Channel_new();
    let t: long = Task_spawn(producer, ch);
    let first = Channel_receive(ch);
    let second = Channel_receive(ch);
    Task_join(t);
    Channel_close(ch);
    io::println(first);
    io::println(second);
}
"#;
    let (output, _) = run(source).expect("channel round trip should succeed");
    assert!(output.contains("hello"), "missing first message: {}", output);
    assert!(output.contains("42"), "missing second message: {}", output);
}

#[test]
fn task_join_returns_value() {
    let source = r#"
public fn double(x: int): int {
    return x * 2;
}

public fn main(): void {
    let t: long = Task_spawn(double, 21);
    let result: int = Task_join(t);
    io::println(result);
}
"#;
    let (output, _) = run(source).expect("task result should cross the boundary");
    assert!(output.contains("42"), "unexpected output: {}", output);
}

#[test]
fn titrate_wrappers_expose_task_and_channel() {
    // Exercises lib/tt/concurrent/Task.tr and the NativeChannel extension in
    // Channel.tr, so the public Titrate surface stays in sync with the natives.
    let source = r#"
import tt::concurrent::Task;
import tt::concurrent::Channel;

public fn producer(ch: long): void {
    Channel_send(ch, "from-task");
}

public fn main(): void {
    let ch: NativeChannel = new NativeChannel();
    let t: Task = new Task(Task_spawn(producer, ch.getHandle()));
    let msg = ch.receive();
    t.join();
    io::println(msg);
}
"#;
    let tokens = lexer::tokenize(source).expect("tokens");
    let ast = parser::parse(tokens).expect("ast");
    let root = PathBuf::from("..");
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler
        .compile_with_modules(&ast, &root)
        .expect("wrappers should compile");
    let mut vm = bytecode::Vm::new();
    vm.set_working_dir(root);
    vm.load_program(compiled);
    vm.run().expect("wrapper program should run");
    let output = vm.output.join("\n");
    assert!(output.contains("from-task"), "unexpected output: {}", output);
}

#[test]
fn non_sendable_argument_is_rejected() {
    let source = r#"
public class Box {
    public int x;

    public fn init(x: int) {
        this.x = x;
    }
}

public fn useBox(b: Box): void {
}

public fn main(): void {
    let b = new Box(1);
    let t: long = Task_spawn(useBox, b);
    Task_join(t);
}
"#;
    let err = run(source).expect_err("a class instance must not cross a task boundary");
    assert!(err.contains("not Send-safe"), "unexpected error: {}", err);
    assert!(err.contains("class instance"), "unexpected error: {}", err);
}
