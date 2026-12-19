// Titrate Alpha 0.2 – bytecode virtual machine: thread natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex as StdMutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

static THREAD_REGISTRY: LazyLock<StdMutex<HashMap<i64, Option<JoinHandle<()>>>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static THREAD_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// Live VM-spawned threads. Os_fork reads this and refuses to fork while any
/// are outstanding, because forking a multithreaded process can deadlock.
static ACTIVE_VM_THREADS: AtomicI64 = AtomicI64::new(0);

pub(crate) fn active_vm_threads() -> i64 {
    ACTIVE_VM_THREADS.load(Ordering::SeqCst)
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

pub(crate) fn native_thread_spawn(args: &[Value]) -> Result<Value, String> {
    // In the bytecode VM the closure argument (args[0]) is executed by
    // call_native_fn in call.rs because Value contains Rc<> which is not
    // Send-safe across threads. The LLVM-compiled runtime has no such hook,
    // so run the compiled task here. Either way this native also spawns a
    // no-op thread to preserve the handle-based join/detach API.
    run_closure_sync(args.first());
    let handle = THREAD_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    ACTIVE_VM_THREADS.fetch_add(1, Ordering::SeqCst);
    let join_handle = thread::spawn(|| {
        // No-op: the task already ran synchronously (run_closure_sync here,
        // or call.rs in the bytecode VM).
    });
    let mut registry = super::lock_registry(&THREAD_REGISTRY)?;
    registry.insert(handle, Some(join_handle));
    Ok(Value::Long(handle))
}

/// Thread_spawnRunnable spawns a thread that runs a simple loop with sleep,
/// checking a shared flag. This is a limited workaround for the VM's inability
/// to send closures across threads. The "runnable handle" points to a stored
/// flag in a separate registry that controls the thread's execution.
/// Currently, this just spawns a no-op thread like Thread_spawn, but the
/// architecture allows future expansion when the VM supports Send-safe closures.
pub(crate) fn native_thread_spawn_runnable(args: &[Value]) -> Result<Value, String> {
    // args[0] = runnable handle (int) - reserved for future use
    let _ = args;
    let handle = THREAD_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    ACTIVE_VM_THREADS.fetch_add(1, Ordering::SeqCst);
    let join_handle = thread::spawn(|| {
        // Placeholder: in the future, this would look up the runnable handle
        // and execute the associated function
    });
    let mut registry = super::lock_registry(&THREAD_REGISTRY)?;
    registry.insert(handle, Some(join_handle));
    Ok(Value::Long(handle))
}

pub(crate) fn native_thread_join(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Thread_join: expected an Int/Long handle".to_string()),
    };
    let join_handle = {
        let mut registry = super::lock_registry(&THREAD_REGISTRY)?;
        registry
            .get_mut(&handle)
            .and_then(|jh| jh.take())
            .ok_or_else(|| "Thread_join: invalid handle or already joined".to_string())?
    };
    ACTIVE_VM_THREADS.fetch_sub(1, Ordering::SeqCst);
    join_handle
        .join()
        .map_err(|_| "Thread_join: thread panicked".to_string())?;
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
    // Use a hash of the thread id since as_u64() is unstable
    let tid = format!("{:?}", std::thread::current().id());
    let hash = tid.chars().fold(0i64, |acc, c| acc.wrapping_mul(31).wrapping_add(c as i64));
    Ok(Value::Long(hash))
}

pub(crate) fn native_thread_detach(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Thread_detach: expected an Int/Long handle".to_string()),
    };
    let mut registry = super::lock_registry(&THREAD_REGISTRY)?;
    if let Some(jh) = registry.get_mut(&handle) {
        // Drop the JoinHandle without joining, effectively detaching the thread
        if jh.take().is_some() {
            ACTIVE_VM_THREADS.fetch_sub(1, Ordering::SeqCst);
        }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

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
}
