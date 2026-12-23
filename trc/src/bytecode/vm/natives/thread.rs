// Titrate Alpha 0.2 – bytecode virtual machine: thread natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use super::task;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex as StdMutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Send-only snapshot of a live thread: the shared record behind both the
/// `tt::concurrent::Thread` object (which wraps a handle) and the
/// `CurrentThread` value returned by `current_thread()`. `ident` is the OS
/// thread identity hash shared with `Thread_currentId`; `target` is the
/// function index the thread runs; `alive` is cleared when the task finishes.
#[derive(Clone, Debug)]
pub(crate) struct ThreadInfo {
    pub ident: i64,
    pub name: String,
    pub daemon: bool,
    /// Read by the registry tests; kept as part of the thread snapshot.
    #[allow(dead_code)]
    pub target: i64,
    pub alive: bool,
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
/// Registry record for the main thread (handle 0). It lives outside `THREADS`
/// so `active_thread_count` can keep counting the main thread separately.
static MAIN_INFO: LazyLock<StdMutex<ThreadInfo>> = LazyLock::new(|| {
    StdMutex::new(ThreadInfo {
        ident: 0,
        name: "MainThread".to_string(),
        daemon: false,
        target: 0,
        alive: true,
    })
});
static THREAD_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// Live VM-spawned threads. Os_fork reads this and refuses to fork while any
/// are outstanding, because forking a multithreaded process can deadlock.
static ACTIVE_VM_THREADS: AtomicI64 = AtomicI64::new(0);

thread_local! {
    /// Handle of the registry entry for the thread running this VM, or 0 on a
    /// thread the registry does not know (the main VM thread).
    static CURRENT_HANDLE: Cell<i64> = const { Cell::new(0) };
    /// Set by `native_thread_spawn` when it already handed the closure to an
    /// isolated OS thread. The `call.rs` hook reads and clears it: when it is
    /// set the VM must not also run the closure on the calling thread.
    static SPAWN_HANDED_OFF: Cell<bool> = const { Cell::new(false) };
}

/// Whether the last `Thread_spawn` already ran its closure on another thread.
/// Clears the flag so a later synchronous fallback is not skipped.
pub(crate) fn take_spawn_handed_off() -> bool {
    SPAWN_HANDED_OFF.with(|flag| flag.replace(false))
}

pub(crate) fn active_vm_threads() -> i64 {
    ACTIVE_VM_THREADS.load(Ordering::SeqCst)
}

/// Stable hash of the calling OS thread's id. `ThreadId::as_u64` is unstable, so
/// the debug form is hashed instead. Shared with the registry and
/// `Thread_currentId`.
///
/// The hash is folded into the positive 31-bit range `[1, 2^31)`. The native
/// ABI reads thread ids through a 32-bit `int`, so a raw 64-bit hash came back
/// negative (or truncated to a different value) on the native backend while the
/// bytecode VM kept the full value. Keeping the id positive and int-sized makes
/// both backends agree. 0 stays reserved for "ident not known yet", and the
/// 31-bit fold can only collide for billions of live threads.
pub(crate) fn current_thread_ident() -> i64 {
    let tid = format!("{:?}", std::thread::current().id());
    let hash = tid
        .chars()
        .fold(0i64, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i64));
    let folded = (hash as u64 & 0x7FFF_FFFF) as i64;
    if folded == 0 {
        1
    } else {
        folded
    }
}

/// Snapshot of the main thread's record, with its ident filled in lazily (the
/// ident is only meaningful on the OS thread that runs the VM).
fn main_thread_info() -> ThreadInfo {
    let mut info = match MAIN_INFO.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if info.ident == 0 && CURRENT_HANDLE.with(Cell::get) == 0 {
        info.ident = current_thread_ident();
    }
    info.clone()
}

/// Shared record for a thread handle: the main thread for handle 0, otherwise
/// the registry entry. `None` once the thread has been joined or detached.
fn handle_info(handle: i64) -> Option<ThreadInfo> {
    if handle == 0 {
        return Some(main_thread_info());
    }
    THREADS.lock().ok()?.get(&handle).map(|slot| slot.info.clone())
}

/// Mutate a thread's shared record. Returns false for an unknown handle.
fn update_info(handle: i64, update: impl FnOnce(&mut ThreadInfo)) -> bool {
    if handle == 0 {
        let mut info = match MAIN_INFO.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if info.ident == 0 && CURRENT_HANDLE.with(Cell::get) == 0 {
            info.ident = current_thread_ident();
        }
        update(&mut info);
        return true;
    }
    match THREADS.lock() {
        Ok(mut registry) => match registry.get_mut(&handle) {
            Some(slot) => {
                update(&mut slot.info);
                true
            }
            None => false,
        },
        Err(_) => false,
    }
}

/// Snapshot of the calling thread. On the main VM thread, or any thread the
/// registry does not track, this is a synthetic `MainThread` entry carrying the
/// real ident; inside a started thread it is the registry entry.
#[allow(dead_code)] // registry query, exercised by tests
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
    main_thread_info()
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
#[allow(dead_code)] // registry query, exercised by tests
pub(crate) fn enumerate_threads() -> Vec<ThreadInfo> {
    let mut threads = vec![main_thread_info()];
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
/// reusing the isolated task model. `requested_name` overrides the default
/// `Thread-<handle>` name and `daemon` is stored in the registry record.
/// Returns `Ok(Some(handle))` when the work was handed to a new thread, or
/// `Ok(None)` when the caller must run it synchronously (no shared program,
/// native closure, or index out of range).
fn spawn_isolated(
    func_idx: usize,
    requested_name: Option<String>,
    daemon: bool,
) -> Result<Option<i64>, String> {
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
    let name = requested_name.unwrap_or_else(|| format!("Thread-{}", handle));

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
                    daemon,
                    target: func_idx as i64,
                    alive: true,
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
        // The task has finished: clear the liveness flag, then drop the ident
        // mapping. The THREADS entry stays until join/detach so active_count
        // keeps CPython's lifetime.
        if let Ok(mut registry) = THREADS.lock() {
            if let Some(slot) = registry.get_mut(&handle) {
                slot.info.alive = false;
            }
        }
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

/// Run a non-capturing native closure (a bare code pointer) on its own OS
/// thread. The native backend has no bytecode program to rebuild a child VM
/// from, so the thread runs the compiled trampoline directly, but it still gets
/// the registry entry and thread-local context a bytecode worker gets:
/// `CURRENT_HANDLE` is set, so `currentThread()` inside the task resolves to
/// this thread's record, and the ident mapping is published while it runs.
fn spawn_native_thread(
    fn_ptr: i64,
    requested_name: Option<String>,
    daemon: bool,
) -> Result<i64, String> {
    let handle = THREAD_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let name = requested_name.unwrap_or_else(|| format!("Thread-{}", handle));
    {
        let mut registry = super::lock_registry(&THREADS)?;
        registry.insert(
            handle,
            ThreadSlot {
                join: None,
                info: ThreadInfo {
                    ident: 0,
                    name: name.clone(),
                    daemon,
                    target: 0,
                    alive: true,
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
        run_closure_sync(Some(&Value::Long(fn_ptr)));
        if let Ok(mut registry) = THREADS.lock() {
            if let Some(slot) = registry.get_mut(&handle) {
                slot.info.alive = false;
            }
        }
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
            Ok(handle)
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

/// True when a `Long` is a native code address rather than a small runnable
/// handle. Bytecode function indices fit in `u16`; native pointers do not.
fn is_native_code_pointer(word: i64) -> bool {
    word > u16::MAX as i64
}

fn handle_arg(args: &[Value], index: usize, what: &str) -> Result<i64, String> {
    match args.get(index) {
        Some(Value::Long(h)) => Ok(*h),
        Some(Value::Int(h)) => Ok(*h as i64),
        _ => Err(format!("{}: expected an Int/Long handle", what)),
    }
}

/// Optional name passed by `Thread.start` as the second argument. An empty
/// string means "use the default Thread-<handle> name".
fn requested_name(args: &[Value]) -> Option<String> {
    match args.get(1) {
        Some(Value::String(name)) if !name.is_empty() => Some(name.to_string()),
        _ => None,
    }
}

/// Daemon flag passed by `Thread.start` as the third argument.
fn requested_daemon(args: &[Value]) -> bool {
    matches!(args.get(2), Some(Value::Bool(true)))
}

fn string_value(text: String) -> Value {
    Value::String(Rc::new(text))
}

pub(crate) fn native_thread_spawn(args: &[Value]) -> Result<Value, String> {
    let name = requested_name(args);
    let daemon = requested_daemon(args);

    // A non-capturing bytecode closure runs on its own OS thread in a fresh VM
    // (the isolated task model). Capturing closures are left to the synchronous
    // path: their upvalues are shared cells aliasing the caller, so any mutation
    // must stay visible to the caller that joins them.
    if let Some(Value::Closure { func_idx, upvalues }) = args.first() {
        if !upvalues.is_empty() {
            log_reason("capturing closure shares the caller's cells; run it synchronously");
        } else if *func_idx <= u16::MAX as usize {
            if let Some(handle) = spawn_isolated(*func_idx, name.clone(), daemon)? {
                SPAWN_HANDED_OFF.with(|flag| flag.set(true));
                return Ok(Value::Long(handle));
            }
        }
    }
    // In the native backend a non-capturing closure marshals as a bare code
    // pointer (a Long). It is Send-safe, so run it on a real OS thread with its
    // registry context instead of synchronously: the task then sees its own
    // thread record and two tasks can overlap.
    if let Some(Value::Long(fn_ptr)) = args.first() {
        if is_native_code_pointer(*fn_ptr) {
            let handle = spawn_native_thread(*fn_ptr, name, daemon)?;
            SPAWN_HANDED_OFF.with(|flag| flag.set(true));
            return Ok(Value::Long(handle));
        }
    }

    // Synchronous fallback. In the bytecode VM the closure (args[0]) is executed
    // by call_native_fn in call.rs because Value contains Rc<> which is not
    // Send-safe; the LLVM-compiled runtime has no such hook, so a native-shaped
    // closure is run here. Either way a no-op thread preserves the handle-based
    // join/detach API.
    //
    // Register first so the closure observes this thread's name and daemon flag
    // through `currentThread()`, and set `CURRENT_HANDLE` while it runs.
    SPAWN_HANDED_OFF.with(|flag| flag.set(false));
    let handle = THREAD_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let name = name.unwrap_or_else(|| format!("Thread-{}", handle));
    {
        let mut registry = super::lock_registry(&THREADS)?;
        registry.insert(
            handle,
            ThreadSlot {
                join: None,
                info: ThreadInfo {
                    ident: current_thread_ident(),
                    name,
                    daemon,
                    target: 0,
                    alive: true,
                },
            },
        );
    }
    ACTIVE_VM_THREADS.fetch_add(1, Ordering::SeqCst);
    let previous_handle = CURRENT_HANDLE.with(|c| c.replace(handle));
    run_closure_sync(args.first());
    CURRENT_HANDLE.with(|c| c.set(previous_handle));
    let join_handle = thread::spawn(|| {
        // No-op: the task already ran synchronously (run_closure_sync here, or
        // call.rs in the bytecode VM).
    });
    let mut registry = super::lock_registry(&THREADS)?;
    if let Some(slot) = registry.get_mut(&handle) {
        slot.join = Some(join_handle);
    }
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
    let name = requested_name(args);
    let daemon = requested_daemon(args);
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
            match spawn_isolated(*func_idx, name, daemon)? {
                Some(handle) => Ok(Value::Long(handle)),
                None => Ok(Value::Long(-1)),
            }
        }
        Some(Value::Function(idx)) => match spawn_isolated(*idx as usize, name, daemon)? {
            Some(handle) => Ok(Value::Long(handle)),
            None => Ok(Value::Long(-1)),
        },
        // A non-capturing native closure arrives as a bare code pointer. Spawn
        // it as a real thread (with registry context) instead of mistaking it
        // for a runnable handle and starting a no-op thread.
        Some(Value::Long(fn_ptr)) if is_native_code_pointer(*fn_ptr) => {
            let handle = spawn_native_thread(*fn_ptr, name, daemon)?;
            SPAWN_HANDED_OFF.with(|flag| flag.set(true));
            Ok(Value::Long(handle))
        }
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
                        name: name.unwrap_or_else(|| format!("Thread-{}", handle)),
                        daemon,
                        target: 0,
                        alive: true,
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

// ---------------------------------------------------------------------------
// Registry-backed Thread record accessors
//
// `Thread_currentHandle` returns the registry handle of the calling thread (0
// for the main thread). The remaining natives read and write the shared
// `ThreadInfo` record behind a handle, so the `tt::concurrent::Thread` object
// and the `CurrentThread` value returned by `current_thread()` observe the same
// name/ident/daemon/liveness. The `.tr` object itself cannot cross into the
// isolated VM a task runs in, so `CurrentThread` is a record that compares
// equal to the started `Thread` by ident, name and daemon.
// ---------------------------------------------------------------------------

pub(crate) fn native_thread_current_handle(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Long(CURRENT_HANDLE.with(Cell::get)))
}

pub(crate) fn native_thread_ident_of(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args, 0, "Thread_identOf")?;
    Ok(Value::Long(handle_info(handle).map(|info| info.ident).unwrap_or(0)))
}

pub(crate) fn native_thread_name_of(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args, 0, "Thread_nameOf")?;
    Ok(string_value(
        handle_info(handle).map(|info| info.name).unwrap_or_default(),
    ))
}

pub(crate) fn native_thread_set_name_of(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args, 0, "Thread_setNameOf")?;
    let name = match args.get(1) {
        Some(Value::String(name)) => name.to_string(),
        _ => return Err("Thread_setNameOf: expected a string name".to_string()),
    };
    if !update_info(handle, |info| info.name = name) {
        return Err(format!("Thread_setNameOf: unknown handle {}", handle));
    }
    Ok(Value::Null)
}

pub(crate) fn native_thread_daemon_of(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args, 0, "Thread_isDaemonOf")?;
    Ok(Value::Bool(
        handle_info(handle).map(|info| info.daemon).unwrap_or(false),
    ))
}

pub(crate) fn native_thread_set_daemon_of(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args, 0, "Thread_setDaemonOf")?;
    let daemon = match args.get(1) {
        Some(Value::Bool(daemon)) => *daemon,
        _ => return Err("Thread_setDaemonOf: expected a bool".to_string()),
    };
    if !update_info(handle, |info| info.daemon = daemon) {
        return Err(format!("Thread_setDaemonOf: unknown handle {}", handle));
    }
    Ok(Value::Null)
}

pub(crate) fn native_thread_is_alive_of(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args, 0, "Thread_isAliveOf")?;
    Ok(Value::Bool(
        handle_info(handle).map(|info| info.alive).unwrap_or(false),
    ))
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

    // The thread registry is process-global, so tests that add or remove
    // entries take this lock instead of observing each other's threads.
    static REGISTRY_TEST_LOCK: StdMutex<()> = StdMutex::new(());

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
            upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Long(capture)))]),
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
        let _guard = REGISTRY_TEST_LOCK.lock().unwrap();
        let nap = load_nap_program();
        let closure = Value::Closure {
            func_idx: nap,
            upvalues: Box::new(Vec::new()),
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
            upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Int(1)))]),
        };
        let result = native_thread_spawn_runnable(&[capturing]).expect("spawn");
        assert_eq!(result, Value::Long(-1), "capturing closure must fall back");
    }

    // Thread_spawn now isolates non-capturing closures: two 300ms workers
    // overlap, and each join returns only after its worker has finished.
    #[test]
    fn thread_spawn_runs_non_capturing_closures_concurrently() {
        let _guard = REGISTRY_TEST_LOCK.lock().unwrap();
        let nap = load_nap_program();
        let closure = Value::Closure {
            func_idx: nap,
            upvalues: Box::new(Vec::new()),
        };

        let started = Instant::now();
        let a = native_thread_spawn(&[closure.clone()]).expect("spawn a");
        let b = native_thread_spawn(&[closure]).expect("spawn b");
        let (Value::Long(ha), Value::Long(hb)) = (a, b) else {
            panic!("Thread_spawn must return handles");
        };

        native_thread_join(&[Value::Long(ha)]).expect("join a");
        native_thread_join(&[Value::Long(hb)]).expect("join b");
        let elapsed = started.elapsed();

        // join waited for the 300ms sleep, but the two threads overlapped.
        assert!(elapsed >= Duration::from_millis(300), "join did not wait: {:?}", elapsed);
        assert!(elapsed < Duration::from_millis(550), "threads ran sequentially: {:?}", elapsed);
    }

    fn compile_and_run(source: &str, entry: &str) -> Value {
        let tokens = crate::lexer::tokenize(source).expect("tokens");
        let ast = crate::parser::parse(tokens).expect("ast");
        let mut compiler = crate::bytecode::Compiler::new();
        let compiled = compiler.compile(&ast).expect("compile");
        let mut vm = crate::bytecode::Vm::new();
        vm.load_program(compiled);
        let idx = task::current_program()
            .expect("program installed")
            .function_index(entry)
            .expect("entry function");
        task::run_function(&mut vm, idx, &[]).expect("run")
    }

    // A capturing closure keeps the synchronous path: it runs on the calling
    // thread before Thread_spawn returns, so the caller sees its mutation.
    #[test]
    fn capturing_closure_runs_synchronously_and_mutates_caller() {
        let _guard = REGISTRY_TEST_LOCK.lock().unwrap();
        let source = r#"
public fn check(): int {
    var n: int = 0;
    let task: fn(): void = fn(): void { n = n + 1; };
    let h: int = Thread_spawn(task);
    let during: int = n;
    Thread_join(h);
    return during;
}

public fn main(): void {
}
"#;
        let value = compile_and_run(source, "check");
        assert_eq!(
            value,
            Value::Int(1),
            "capturing closure must have run before Thread_spawn returned"
        );
    }

    #[test]
    fn native_code_pointer_spawns_a_running_thread() {
        // A non-capturing native closure marshals as a bare code pointer (a
        // Long). It must be recognized as code and run on a real thread with
        // its registry context, not mistaken for a runnable handle.
        static RAN: AtomicI64 = AtomicI64::new(0);
        unsafe extern "C" fn mark(_capture: *mut u8) {
            RAN.fetch_add(1, Ordering::SeqCst);
        }
        let fn_ptr = mark as *const () as i64;
        if !is_native_code_pointer(fn_ptr) {
            return; // code address below u16::MAX: nothing to distinguish
        }
        let _guard = REGISTRY_TEST_LOCK.lock().unwrap();
        let before = active_thread_count();
        let handle = match native_thread_spawn_runnable(&[Value::Long(fn_ptr)]).expect("spawn") {
            Value::Long(h) => h,
            other => panic!("expected a handle, got {:?}", other),
        };
        assert!(handle >= 0, "code pointer must not fall back to a no-op handle");
        // The worker publishes its handle, so currentThread resolves to it.
        native_thread_join(&[Value::Long(handle)]).expect("join");
        assert_eq!(RAN.load(Ordering::SeqCst), 1, "the task never ran");
        assert_eq!(active_thread_count(), before, "thread was not cleared on join");
    }

    #[test]
    fn current_thread_ident_is_positive_and_int_sized() {
        // The native ABI truncates thread ids to a 32-bit int, so the ident
        // must already be a positive value that survives that truncation.
        let ident = current_thread_ident();
        assert!(ident > 0, "ident must be positive, got {}", ident);
        assert!(
            ident <= i32::MAX as i64,
            "ident must fit a 32-bit int, got {}",
            ident
        );
        assert_eq!(ident, ident as i32 as i64, "ident must survive i32 truncation");
        assert_eq!(ident, current_thread_ident(), "ident must be stable per thread");
    }

    #[test]
    fn main_thread_ident_matches_current_id() {
        // MAIN_INFO is process-global and filled by the first VM thread that
        // reads it, so compare its shape, not this test thread's exact value.
        let main = handle_info(0).expect("main record");
        assert!(main.ident > 0, "main ident must be positive, got {}", main.ident);
        assert_eq!(
            main.ident,
            main.ident as i32 as i64,
            "main ident must survive i32 truncation"
        );
        assert_eq!(
            native_thread_current_id(&[]).unwrap(),
            Value::Long(current_thread_ident()),
            "currentId must report the calling thread's normalized ident"
        );
    }

    #[test]
    fn current_handle_is_zero_on_main() {
        assert_eq!(native_thread_current_handle(&[]).unwrap(), Value::Long(0));
        let main = handle_info(0).expect("main record");
        assert_eq!(main.name, "MainThread");
        assert_ne!(main.ident, 0);
        assert!(main.alive);
    }

    #[test]
    fn registry_backs_name_daemon_and_liveness() {
        let _guard = REGISTRY_TEST_LOCK.lock().unwrap();
        let nap = load_nap_program();
        let closure = Value::Closure {
            func_idx: nap,
            upvalues: Box::new(Vec::new()),
        };
        let handle = match native_thread_spawn_runnable(&[
            closure,
            string_value("worker".to_string()),
            Value::Bool(true),
        ])
        .expect("spawn")
        {
            Value::Long(h) => h,
            other => panic!("expected a handle, got {:?}", other),
        };

        assert_eq!(
            native_thread_name_of(&[Value::Long(handle)]).unwrap(),
            string_value("worker".to_string())
        );
        assert_eq!(
            native_thread_daemon_of(&[Value::Long(handle)]).unwrap(),
            Value::Bool(true)
        );
        assert_eq!(
            native_thread_is_alive_of(&[Value::Long(handle)]).unwrap(),
            Value::Bool(true)
        );

        native_thread_set_name_of(&[Value::Long(handle), string_value("renamed".to_string())])
            .expect("rename");
        assert_eq!(
            native_thread_name_of(&[Value::Long(handle)]).unwrap(),
            string_value("renamed".to_string())
        );

        native_thread_join(&[Value::Long(handle)]).expect("join");
        assert_eq!(
            native_thread_is_alive_of(&[Value::Long(handle)]).unwrap(),
            Value::Bool(false),
            "a joined thread must disappear from the registry"
        );
    }

    #[test]
    fn current_thread_info_inside_worker_reads_registry() {
        let _guard = REGISTRY_TEST_LOCK.lock().unwrap();
        let handle = THREAD_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
        {
            let mut registry = THREADS.lock().unwrap();
            registry.insert(
                handle,
                ThreadSlot {
                    join: None,
                    info: ThreadInfo {
                        ident: 1234,
                        name: "synthetic".to_string(),
                        daemon: true,
                        target: 0,
                        alive: true,
                    },
                },
            );
        }
        std::thread::spawn(move || {
            CURRENT_HANDLE.with(|c| c.set(handle));
            let info = current_thread_info();
            assert_eq!(info.name, "synthetic");
            assert_eq!(info.ident, 1234);
            assert!(info.daemon);
            CURRENT_HANDLE.with(|c| c.set(0));
        })
        .join()
        .expect("worker");
        unregister(handle);
    }
}
