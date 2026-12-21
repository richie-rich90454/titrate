// Titrate Alpha 0.2 – bytecode virtual machine: thread natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use super::task;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex as StdMutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Send-only snapshot of a live thread (the CPython `Thread` fields that can be
/// observed from any thread). `ident` is the OS thread identity hash shared with
/// `Thread_currentId`; `target` is the function index the thread runs.
#[derive(Clone, Debug)]
#[allow(dead_code)] // name/daemon/target are read by the registry tests and future .tr bindings
pub(crate) struct ThreadInfo {
    pub ident: i64,
    pub name: String,
    pub daemon: bool,
    pub target: i64,
}

struct ThreadSlot {
    join: Option<JoinHandle<()>>,
    info: ThreadInfo,
}

/// Handle -> live thread. Populated by `start`, cleared by `join`/`detach`.
static THREADS: LazyLock<StdMutex<HashMap<i64, ThreadSlot>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
/// OS thread ident -> handle, so `current_thread` can resolve the calling
/// thread without any VM state. Filled in by the worker when it starts.
static IDENT_TO_HANDLE: LazyLock<StdMutex<HashMap<i64, i64>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static THREAD_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// Live VM-spawned threads. Os_fork reads this and refuses to fork while any
/// are outstanding, because forking a multithreaded process can deadlock.
static ACTIVE_VM_THREADS: AtomicI64 = AtomicI64::new(0);

thread_local! {
    /// Handle of the registry entry for the thread running this VM, or 0 on a
    /// thread the registry does not know (the main VM thread).
    static CURRENT_HANDLE: Cell<i64> = const { Cell::new(0) };
}

pub(crate) fn active_vm_threads() -> i64 {
    ACTIVE_VM_THREADS.load(Ordering::SeqCst)
}

/// Stable hash of the calling OS thread's id. `ThreadId::as_u64` is unstable, so
/// the debug form is hashed instead. Shared with the registry and
/// `Thread_currentId`.
pub(crate) fn current_thread_ident() -> i64 {
    let tid = format!("{:?}", std::thread::current().id());
    tid.chars()
        .fold(0i64, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i64))
}

/// Snapshot of the calling thread. On the main VM thread, or any thread the
/// registry does not track, this is a synthetic `MainThread` entry carrying the
/// real ident; inside a started thread it is the registry entry.
#[allow(dead_code)] // registry query, exercised by tests; no .tr binding exists yet
pub(crate) fn current_thread_info() -> ThreadInfo {
    let handle = CURRENT_HANDLE.with(Cell::get);
    if handle != 0 {
        if let Ok(registry) = THREADS.lock() {
            if let Some(slot) = registry.get(&handle) {
                return slot.info.clone();
            }
        }
        if let Ok(idents) = IDENT_TO_HANDLE.lock() {
            if let Some(&h) = idents.get(&current_thread_ident()) {
                if let Ok(registry) = THREADS.lock() {
                    if let Some(slot) = registry.get(&h) {
                        return slot.info.clone();
                    }
                }
            }
        }
    }
    ThreadInfo {
        ident: current_thread_ident(),
        name: "MainThread".to_string(),
        daemon: false,
        target: 0,
    }
}

/// Number of live threads: the main VM thread plus every started thread that
/// has not been joined or detached (CPython `threading.active_count`).
#[allow(dead_code)] // registry query, exercised by tests; no .tr binding exists yet
pub(crate) fn active_thread_count() -> i64 {
    let tracked = THREADS.lock().map(|r| r.len() as i64).unwrap_or(0);
    tracked + 1
}

/// Snapshot of every live thread, main thread first
/// (CPython `threading.enumerate`).
#[allow(dead_code)] // registry query, exercised by tests; no .tr binding exists yet
pub(crate) fn enumerate_threads() -> Vec<ThreadInfo> {
    let main = ThreadInfo {
        ident: current_thread_ident(),
        name: "MainThread".to_string(),
        daemon: false,
        target: 0,
    };
    let mut threads = vec![main];
    if let Ok(registry) = THREADS.lock() {
        for slot in registry.values() {
            threads.push(slot.info.clone());
        }
    }
    threads
}

/// Remove a registry entry and its ident mapping. Idempotent.
fn unregister(handle: i64) {
    let ident = {
        let mut registry = match THREADS.lock() {
            Ok(r) => r,
            Err(_) => return,
        };
        registry.remove(&handle).map(|slot| slot.info.ident).unwrap_or(0)
    };
    if ident != 0 {
        if let Ok(mut idents) = IDENT_TO_HANDLE.lock() {
            idents.remove(&ident);
        }
    }
}

fn log_reason(reason: &str) {
    if std::env::var_os("TITRATE_THREAD_DEBUG").is_some() {
        eprintln!("Thread: falling back to synchronous execution: {}", reason);
    }
}

/// Run a task closure synchronously on the calling thread.
///
/// In the bytecode VM the closure is executed by `call.rs` after this native
/// returns (its `func_idx` is a small bytecode index, and `Value` is not
/// Send-safe). In the LLVM-compiled runtime the closure arrives as
/// `{fn_ptr, capture}`: `func_idx` is the real code address of the trampoline
/// `extern "C" fn(capture: *mut u8) -> ret` and the single upvalue holds the
/// capture buffer pointer as a `Long`. Only that native shape is invoked here;
/// bytecode closures are left to the VM caller.
fn run_closure_sync(closure: Option<&Value>) {
    let (fn_ptr, capture) = match closure {
        Some(Value::Closure { func_idx, upvalues }) if *func_idx > u16::MAX as usize => {
            let capture = match upvalues.first().map(|u| u.borrow().clone()) {
                Some(Value::Long(c)) => c as *mut u8,
                _ => std::ptr::null_mut(),
            };
            (*func_idx, capture)
        }
        // A non-capturing closure marshals as a bare Long: the capture word is
        // zero, so the ABI cannot distinguish it from the function address.
        Some(Value::Long(fn_ptr)) if *fn_ptr > u16::MAX as i64 => {
            (*fn_ptr as usize, std::ptr::null_mut())
        }
        _ => return,
    };
    // The task is declared `fn(): void`, so the trampoline has no sret param.
    let task: unsafe extern "C" fn(*mut u8) = unsafe { std::mem::transmute(fn_ptr) };
    unsafe { task(capture) };
}

/// Run a non-capturing bytecode closure on its own OS thread in a fresh VM,
/// reusing the isolated task model. Returns `Ok(Some(handle))` when the work
/// was handed to a new thread, or `Ok(None)` when the caller must run it
/// synchronously (no shared program, native closure, or index out of range).
fn spawn_isolated(func_idx: usize) -> Result<Option<i64>, String> {
    let Some(program) = task::current_program() else {
        log_reason("no program code is installed for this VM");
        return Ok(None);
    };
    if func_idx >= program.function_count() {
        log_reason("closure function index is out of range");
        return Ok(None);
    }
    let policy = task::PolicySnapshot::capture();
    let handle = THREAD_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let name = format!("Thread-{}", handle);

    // Register before spawning so active_count observes the thread synchronously,
    // exactly like the CPython Thread object being alive right after start().
    {
        let mut registry = super::lock_registry(&THREADS)?;
        registry.insert(
            handle,
            ThreadSlot {
                join: None,
                info: ThreadInfo {
                    ident: 0,
                    name: name.clone(),
                    daemon: false,
                    target: func_idx as i64,
                },
            },
        );
    }
    ACTIVE_VM_THREADS.fetch_add(1, Ordering::SeqCst);

    let spawned = thread::Builder::new().name(name).spawn(move || {
        CURRENT_HANDLE.with(|c| c.set(handle));
        let ident = current_thread_ident();
        if let Ok(mut registry) = THREADS.lock() {
            if let Some(slot) = registry.get_mut(&handle) {
                slot.info.ident = ident;
            }
        }
        if let Ok(mut idents) = IDENT_TO_HANDLE.lock() {
            idents.insert(ident, handle);
        }
        task::install_program(program.clone());
        let mut vm = task::build_vm(&program);
        vm.set_policy(policy.to_policy());
        if let Err(err) = task::run_function(&mut vm, func_idx, &[]) {
            log_reason(&format!("thread {} task failed: {}", handle, err));
        }
        // Drop the ident mapping now that the thread is done; the THREADS entry
        // stays until join/detach so active_count keeps CPython's lifetime.
        if let Ok(mut idents) = IDENT_TO_HANDLE.lock() {
            idents.remove(&ident);
        }
        CURRENT_HANDLE.with(|c| c.set(0));
    });

    match spawned {
        Ok(join_handle) => {
            let mut registry = super::lock_registry(&THREADS)?;
            if let Some(slot) = registry.get_mut(&handle) {
                slot.join = Some(join_handle);
            }
            Ok(Some(handle))
        }
        Err(e) => {
            ACTIVE_VM_THREADS.fetch_sub(1, Ordering::SeqCst);
            if let Ok(mut registry) = THREADS.lock() {
                registry.remove(&handle);
            }
            Err(format!("Thread_spawn: failed to start thread: {}", e))
        }
    }
}

pub(crate) fn native_thread_spawn(args: &[Value]) -> Result<Value, String> {
    // In the bytecode VM the closure argument (args[0]) is executed by
    // call_native_fn in call.rs because Value contains Rc<> which is not
    // Send-safe. The LLVM-compiled runtime has no such hook, so run the
    // compiled task here. Either way this native also spawns a no-op thread to
    // preserve the handle-based join/detach API.
    run_closure_sync(args.first());
    let handle = THREAD_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    ACTIVE_VM_THREADS.fetch_add(1, Ordering::SeqCst);
    let join_handle = thread::spawn(|| {
        // No-op: the task already ran synchronously (run_closure_sync here, or
        // call.rs in the bytecode VM).
    });
    let mut registry = super::lock_registry(&THREADS)?;
    registry.insert(
        handle,
        ThreadSlot {
            join: Some(join_handle),
            info: ThreadInfo {
                ident: 0,
                name: format!("Thread-{}", handle),
                daemon: false,
                target: 0,
            },
        },
    );
    Ok(Value::Long(handle))
}

/// Thread_spawnRunnable spawns a thread. Two argument shapes are accepted:
///
/// * a non-capturing bytecode closure: run it on a new OS thread in a fresh VM
///   (the isolated task model) and return its handle. Capturing closures fall
///   back to `-1` so the caller can run them synchronously with `Thread_spawn`,
///   because their `Rc` upvalues (and the mutations the caller observes) cannot
///   cross a thread boundary.
/// * an Int/Long runnable handle: legacy path that spawns a no-op thread and
///   returns its handle (reserved for future runnable support).
pub(crate) fn native_thread_spawn_runnable(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::Closure { func_idx, upvalues }) => {
            if !upvalues.is_empty() {
                log_reason("capturing closure is not Send-safe; run it synchronously");
                return Ok(Value::Long(-1));
            }
            if *func_idx > u16::MAX as usize {
                log_reason("native closure is not bytecode; run it synchronously");
                return Ok(Value::Long(-1));
            }
            match spawn_isolated(*func_idx)? {
                Some(handle) => Ok(Value::Long(handle)),
                None => Ok(Value::Long(-1)),
            }
        }
        Some(Value::Function(idx)) => match spawn_isolated(*idx as usize)? {
            Some(handle) => Ok(Value::Long(handle)),
            None => Ok(Value::Long(-1)),
        },
        Some(Value::Int(_)) | Some(Value::Long(_)) => {
            let handle = THREAD_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
            ACTIVE_VM_THREADS.fetch_add(1, Ordering::SeqCst);
            let join_handle = thread::spawn(|| {
                // Placeholder: a future runnable handle would look up and run
                // its associated function here.
            });
            let mut registry = super::lock_registry(&THREADS)?;
            registry.insert(
                handle,
                ThreadSlot {
                    join: Some(join_handle),
                    info: ThreadInfo {
                        ident: 0,
                        name: format!("Thread-{}", handle),
                        daemon: false,
                        target: 0,
                    },
                },
            );
            Ok(Value::Long(handle))
        }
        _ => Ok(Value::Long(-1)),
    }
}

pub(crate) fn native_thread_join(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Thread_join: expected an Int/Long handle".to_string()),
    };
    let join_handle = {
        let mut registry = super::lock_registry(&THREADS)?;
        let slot = registry
            .get_mut(&handle)
            .ok_or_else(|| "Thread_join: invalid handle or already joined".to_string())?;
        slot.join
            .take()
            .ok_or_else(|| "Thread_join: invalid handle or already joined".to_string())?
    };
    let result = join_handle
        .join()
        .map_err(|_| "Thread_join: thread panicked".to_string());
    unregister(handle);
    ACTIVE_VM_THREADS.fetch_sub(1, Ordering::SeqCst);
    result?;
    Ok(Value::Null)
}

pub(crate) fn native_thread_sleep(args: &[Value]) -> Result<Value, String> {
    let ms = match args.first() {
        Some(Value::Long(ms)) => *ms,
        Some(Value::Int(ms)) => *ms as i64,
        _ => return Err("Thread_sleep: expected an Int argument".to_string()),
    };
    thread::sleep(Duration::from_millis(ms as u64));
    Ok(Value::Null)
}

pub(crate) fn native_thread_yield(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    thread::yield_now();
    Ok(Value::Null)
}

pub(crate) fn native_thread_get_id(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Thread_getId: expected an Int/Long handle".to_string()),
    };
    Ok(Value::Long(handle))
}

pub(crate) fn native_thread_current_id(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Long(current_thread_ident()))
}

pub(crate) fn native_thread_detach(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Thread_detach: expected an Int/Long handle".to_string()),
    };
    {
        let mut registry = super::lock_registry(&THREADS)?;
        if let Some(slot) = registry.get_mut(&handle) {
            // Drop the JoinHandle without joining, effectively detaching.
            if slot.join.take().is_some() {
                ACTIVE_VM_THREADS.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }
    unregister(handle);
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Instant;

    // Per-test-thread counter so parallel tests cannot observe each other.
    thread_local! {
        static CALLS: Cell<i64> = const { Cell::new(0) };
    }

    fn calls() -> i64 {
        CALLS.with(Cell::get)
    }

    unsafe extern "C" fn counting_task(capture: *mut u8) {
        CALLS.with(|c| c.set(c.get() + 1));
        if !capture.is_null() {
            let cell = capture as *mut i64;
            unsafe { *cell += 1 };
        }
    }

    fn native_closure(fn_ptr: usize, capture: i64) -> Value {
        Value::Closure {
            func_idx: fn_ptr,
            upvalues: vec![Rc::new(RefCell::new(Value::Long(capture)))],
        }
    }

    #[test]
    fn runs_native_closure_with_capture() {
        let mut cell = 41i64;
        let closure = native_closure(counting_task as *const () as usize, &mut cell as *mut i64 as i64);
        run_closure_sync(Some(&closure));
        assert_eq!(cell, 42);
        assert_eq!(calls(), 1);
    }

    #[test]
    fn runs_non_capturing_closure_marshalled_as_long() {
        let before = calls();
        run_closure_sync(Some(&Value::Long(counting_task as *const () as usize as i64)));
        assert_eq!(calls(), before + 1);
    }

    #[test]
    fn ignores_bytecode_closure() {
        // The VM executes closures itself; a small func_idx is a bytecode
        // index, not a code address, and must not be called here.
        let before = calls();
        run_closure_sync(Some(&native_closure(3, 7)));
        assert_eq!(calls(), before);
    }

    fn load_nap_program() -> usize {
        let source = r#"
public fn nap(): void {
    Thread_sleep(300);
}

public fn main(): void {
}
"#;
        let tokens = crate::lexer::tokenize(source).expect("tokens");
        let ast = crate::parser::parse(tokens).expect("ast");
        let mut compiler = crate::bytecode::Compiler::new();
        let compiled = compiler.compile(&ast).expect("compile");
        let mut vm = crate::bytecode::Vm::new();
        vm.load_program(compiled);
        task::current_program()
            .expect("program installed")
            .function_index("nap")
            .expect("nap function")
    }

    #[test]
    fn isolated_threads_run_concurrently_and_register() {
        // Each thread sleeps 300ms. Sequential execution needs >=600ms;
        // concurrent execution finishes in roughly 300ms.
        let nap = load_nap_program();
        let closure = Value::Closure {
            func_idx: nap,
            upvalues: Vec::new(),
        };

        let before = active_thread_count();
        let started = Instant::now();
        let a = match native_thread_spawn_runnable(&[closure.clone()]).expect("spawn a") {
            Value::Long(h) => h,
            other => panic!("expected a handle, got {:?}", other),
        };
        let b = match native_thread_spawn_runnable(&[closure]).expect("spawn b") {
            Value::Long(h) => h,
            other => panic!("expected a handle, got {:?}", other),
        };
        assert!(a >= 0 && b >= 0, "isolated spawn returned a fallback marker");
        assert!(active_thread_count() >= before + 2, "threads were not registered on start");

        // The workers record their own ident shortly after starting.
        let deadline = Instant::now() + Duration::from_millis(200);
        let registered = loop {
            {
                let idents = IDENT_TO_HANDLE.lock().unwrap();
                if idents.values().any(|h| *h == a) && idents.values().any(|h| *h == b) {
                    break true;
                }
            }
            if Instant::now() > deadline {
                break false;
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert!(registered, "worker idents were not registered");

        {
            let registry = THREADS.lock().unwrap();
            let slot = registry.get(&a).expect("a registered");
            assert_eq!(slot.info.name, format!("Thread-{}", a));
            assert_ne!(slot.info.ident, 0, "ident should be filled by the worker");
            assert_eq!(slot.info.target, nap as i64);
        }

        native_thread_join(&[Value::Long(a)]).expect("join a");
        native_thread_join(&[Value::Long(b)]).expect("join b");
        assert_eq!(active_thread_count(), before, "threads were not cleared on join");

        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(550),
            "two 300ms threads took {:?}; they did not run concurrently",
            elapsed
        );
    }

    #[test]
    fn capturing_closure_falls_back_to_synchronous() {
        let nap = load_nap_program();
        let capturing = Value::Closure {
            func_idx: nap,
            upvalues: vec![Rc::new(RefCell::new(Value::Int(1)))],
        };
        let result = native_thread_spawn_runnable(&[capturing]).expect("spawn");
        assert_eq!(result, Value::Long(-1), "capturing closure must fall back");
    }
}
