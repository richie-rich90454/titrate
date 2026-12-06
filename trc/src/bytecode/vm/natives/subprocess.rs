// Titrate Alpha 0.2 – bytecode virtual machine: subprocess natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use std::collections::HashMap;
use std::process::Child;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex as StdMutex};

// ---------------------------------------------------------------------------
// Live process registry for Popen-style control (spawn without waiting)
// ---------------------------------------------------------------------------

static POPEN_REGISTRY: LazyLock<StdMutex<HashMap<i64, Child>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static POPEN_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

fn popen_handle(args: &[Value], name: &str) -> Result<i64, String> {
    match args.first() {
        Some(Value::Long(h)) => Ok(*h),
        Some(Value::Int(h)) => Ok(*h as i64),
        _ => Err(format!("{}: expected an Int/Long handle", name)),
    }
}

/// Subprocess_popenSpawn(commandLine: String) -> Long handle
///
/// Starts the command through the platform shell and keeps the child alive in
/// a registry so later natives can inspect, signal, or reap it.
pub(crate) fn native_subprocess_popen_spawn(args: &[Value]) -> Result<Value, String> {
    let program = match args.first() {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("Subprocess_popenSpawn: expected a String command line".to_string()),
    };
    let mut cmd = shell_command(&program);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let child = cmd
        .spawn()
        .map_err(|e| format!("Subprocess_popenSpawn: failed to spawn '{}': {}", program, e))?;
    let handle = POPEN_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let mut registry = super::lock_registry(&POPEN_REGISTRY)?;
    registry.insert(handle, child);
    Ok(Value::Long(handle))
}

/// Subprocess_popenPid(handle: Long) -> Int
///
/// Returns the OS process id for a live handle, or 0 when it is unknown.
pub(crate) fn native_subprocess_popen_pid(args: &[Value]) -> Result<Value, String> {
    let handle = popen_handle(args, "Subprocess_popenPid")?;
    let mut registry = super::lock_registry(&POPEN_REGISTRY)?;
    if let Some(child) = registry.get_mut(&handle) {
        return Ok(Value::Int(child.id() as i32));
    }
    Ok(Value::Int(0))
}

/// Subprocess_popenRunning(handle: Long) -> Bool
///
/// True while the child exists and has not exited.
pub(crate) fn native_subprocess_popen_running(args: &[Value]) -> Result<Value, String> {
    let handle = popen_handle(args, "Subprocess_popenRunning")?;
    let mut registry = super::lock_registry(&POPEN_REGISTRY)?;
    if let Some(child) = registry.get_mut(&handle) {
        let exited = matches!(child.try_wait(), Ok(Some(_)));
        return Ok(Value::Bool(!exited));
    }
    Ok(Value::Bool(false))
}

/// Subprocess_popenSignal(handle: Long, signal: Int) -> Int
///
/// Sends a signal to the child. Only a live child in the registry is ever
/// signaled, so pid 0 or a recycled pid can never reach kill(2). Returns 0 on
/// success and -1 for an unknown handle or failed signal.
pub(crate) fn native_subprocess_popen_signal(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Subprocess_popenSignal: expected (handle, signal)".to_string());
    }
    let handle = popen_handle(args, "Subprocess_popenSignal")?;
    let sig = args[1].to_i64().unwrap_or(0) as i32;
    let mut registry = super::lock_registry(&POPEN_REGISTRY)?;
    let child = match registry.get_mut(&handle) {
        Some(child) => child,
        None => return Ok(Value::Int(-1)),
    };
    if matches!(child.try_wait(), Ok(Some(_))) {
        return Ok(Value::Int(-1));
    }
    #[cfg(unix)]
    let ok = sig == 0 || unsafe { libc::kill(child.id() as libc::pid_t, sig) } == 0;
    #[cfg(not(unix))]
    let ok = sig == 0 || child.kill().is_ok();
    Ok(Value::Int(if ok { 0 } else { -1 }))
}

/// Subprocess_popenWait(handle: Long, timeoutMs: Long) -> Int exit code
///
/// Reaps the child, killing it after the timeout (a timeout returns -1). An
/// unknown handle also returns -1.
pub(crate) fn native_subprocess_popen_wait(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Subprocess_popenWait: expected (handle, timeoutMs)".to_string());
    }
    let handle = popen_handle(args, "Subprocess_popenWait")?;
    let timeout_ms = args[1].to_i64().unwrap_or(-1);
    let mut child = {
        let mut registry = super::lock_registry(&POPEN_REGISTRY)?;
        match registry.remove(&handle) {
            Some(child) => child,
            None => return Ok(Value::Int(-1)),
        }
    };
    let pid = child.id() as i64;
    let status = wait_child_with_timeout(&mut child, pid, timeout_ms, "Subprocess_popenWait")?;
    Ok(Value::Int(status))
}

// ---------------------------------------------------------------------------
// Popen wait helper
// ---------------------------------------------------------------------------

fn wait_child_with_timeout(
    child: &mut Child,
    pid: i64,
    timeout_ms: i64,
    what: &str,
) -> Result<i32, String> {
    let deadline = if timeout_ms < 0 {
        None
    } else {
        Some(std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64))
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code().unwrap_or(-1)),
            Ok(None) => {
                if let Some(deadline) = deadline {
                    if std::time::Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Ok(-1);
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return Err(format!("{}: failed to wait for pid {}: {}", what, pid, e)),
        }
    }
}

pub(crate) fn native_subprocess_run(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Subprocess_run: expected at least 1 argument (command)".to_string());
    }
    let program = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Subprocess_run: expected String command".to_string()),
    };
    // When a single command string is passed, route it through the platform
    // shell so shell builtins (echo, dir, type, etc.) and shell syntax work.
    // When extra arguments are passed, treat the first as a program path and
    // the rest as argv (no shell interpretation).
    let mut cmd = if args.len() == 1 {
        let (shell, shell_arg) = if cfg!(target_os = "windows") {
            ("cmd", "/C")
        } else {
            ("sh", "-c")
        };
        let mut c = std::process::Command::new(shell);
        c.arg(shell_arg).arg(&program);
        c
    } else {
        let mut c = std::process::Command::new(&program);
        for arg in &args[1..] {
            match arg {
                Value::String(s) => { c.arg(s.as_str()); }
                other => { c.arg(format!("{:?}", other)); }
            }
        }
        c
    };
    let status = cmd.status()
        .map_err(|e| format!("Subprocess_run: failed to execute '{}': {}", program, e))?;
    Ok(Value::Int(status.code().unwrap_or(-1)))
}

pub(crate) fn native_subprocess_exec(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Subprocess_exec: expected at least 1 argument (command)".to_string());
    }
    let program = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Subprocess_exec: expected String command".to_string()),
    };
    // When a single command string is passed, route it through the platform
    // shell so shell builtins (echo, dir, type, etc.) and shell syntax work.
    // When extra arguments are passed, treat the first as a program path and
    // the rest as argv (no shell interpretation).
    let mut cmd = if args.len() == 1 {
        let (shell, shell_arg) = if cfg!(target_os = "windows") {
            ("cmd", "/C")
        } else {
            ("sh", "-c")
        };
        let mut c = std::process::Command::new(shell);
        c.arg(shell_arg).arg(&program);
        c
    } else {
        let mut c = std::process::Command::new(&program);
        for arg in &args[1..] {
            match arg {
                Value::String(s) => { c.arg(s.as_str()); }
                other => { c.arg(format!("{:?}", other)); }
            }
        }
        c
    };
    let output = cmd.output()
        .map_err(|e| format!("Subprocess_exec: failed to execute '{}': {}", program, e))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    Ok(Value::String(Rc::new(stdout)))
}

/// Pipe input data to a command's stdin and return captured stdout.
/// Args: (command: String, [args...], input: String) — the last string arg is
/// treated as stdin input when it is preceded by at least one command arg.
/// Simpler contract: (command: String, input: String).
pub(crate) fn native_subprocess_popen_write(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Subprocess_popenWrite: expected at least 2 arguments (command, input)".to_string());
    }
    let program = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Subprocess_popenWrite: expected String command".to_string()),
    };
    let input = match &args[1] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Subprocess_popenWrite: expected String input".to_string()),
    };
    // On Windows, use cmd /c for shell-like behaviour; on Unix, use sh -c.
    let (shell, shell_arg) = if cfg!(target_os = "windows") {
        ("cmd", "/C")
    } else {
        ("sh", "-c")
    };
    let mut cmd = std::process::Command::new(shell);
    cmd.arg(shell_arg).arg(&program);
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn()
        .map_err(|e| format!("Subprocess_popenWrite: failed to spawn '{}': {}", program, e))?;

    use std::io::Write;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let output = child.wait_with_output()
        .map_err(|e| format!("Subprocess_popenWrite: failed to collect output: {}", e))?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    Ok(Value::String(Rc::new(stdout)))
}

// ---------------------------------------------------------------------------
// Full-result execution backing tt::lang::Subprocess (Popen)
// ---------------------------------------------------------------------------

/// Build a shell command for a command line so shell builtins (echo, dir,
/// type) and shell syntax work on every platform.
fn shell_command(program: &str) -> std::process::Command {
    let (shell, shell_arg) = if cfg!(target_os = "windows") {
        ("cmd", "/C")
    } else {
        ("sh", "-c")
    };
    let mut cmd = std::process::Command::new(shell);
    cmd.arg(shell_arg).arg(program);
    cmd
}

/// Construct the tt::lang::Subprocess.SubprocessResult value the stdlib
/// Popen class reads (fields stdout/stderr/returnCode/pid).
fn subprocess_result(stdout: String, stderr: String, code: i32, pid: i64) -> Value {
    let mut fields = HashMap::new();
    fields.insert("stdout".to_string(), Value::String(Rc::new(stdout)));
    fields.insert("stderr".to_string(), Value::String(Rc::new(stderr)));
    fields.insert("returnCode".to_string(), Value::Int(code));
    fields.insert("pid".to_string(), Value::Int(pid as i32));
    Value::ClassInstance {
        class_name: "SubprocessResult".to_string(),
        fields: Rc::new(std::cell::RefCell::new(fields)),
        vtable: HashMap::new(),
    }
}

/// Wait for `child` up to `timeout_ms` and collect piped stdout/stderr.
/// A negative timeout waits forever. On expiry the child is killed and
/// reaped, and the output readers are joined, before returning the error.
fn wait_with_timeout_ms(
    mut child: std::process::Child,
    pid: i64,
    timeout_ms: i64,
    what: &str,
) -> Result<Value, String> {
    use std::io::Read;
    use std::time::{Duration, Instant};

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_thread = stdout_pipe.map(|pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let mut limited = pipe.take(super::MAX_IO_BYTES as u64 + 1);
            let _ = limited.read_to_end(&mut bytes);
            bytes.truncate(super::MAX_IO_BYTES);
            bytes
        })
    });
    let stderr_thread = stderr_pipe.map(|pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let mut limited = pipe.take(super::MAX_IO_BYTES as u64 + 1);
            let _ = limited.read_to_end(&mut bytes);
            bytes.truncate(super::MAX_IO_BYTES);
            bytes
        })
    });

    let deadline = if timeout_ms < 0 {
        None
    } else {
        Some(Instant::now() + Duration::from_millis(timeout_ms as u64))
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = stdout_thread
                    .map(|t| t.join().unwrap_or_default())
                    .unwrap_or_default();
                let stderr = stderr_thread
                    .map(|t| t.join().unwrap_or_default())
                    .unwrap_or_default();
                return Ok(subprocess_result(
                    String::from_utf8_lossy(&stdout).to_string(),
                    String::from_utf8_lossy(&stderr).to_string(),
                    status.code().unwrap_or(-1),
                    pid,
                ));
            }
            Ok(None) => {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(t) = stdout_thread {
                        let _ = t.join();
                    }
                    if let Some(t) = stderr_thread {
                        let _ = t.join();
                    }
                    return Err(format!(
                        "{}: timed out after {} ms (pid {})",
                        what, timeout_ms, pid
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{}: failed to collect output: {}", what, e));
            }
        }
    }
}

/// Subprocess_runFull(commandLine: String) -> SubprocessResult
pub(crate) fn native_subprocess_run_full(args: &[Value]) -> Result<Value, String> {
    let program = match args.first() {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("Subprocess_runFull: expected a String command line".to_string()),
    };
    let mut cmd = shell_command(&program);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let child = cmd
        .spawn()
        .map_err(|e| format!("Subprocess_runFull: failed to spawn '{}': {}", program, e))?;
    let pid = child.id() as i64;
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Subprocess_runFull: failed to collect output: {}", e))?;
    Ok(subprocess_result(
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
        output.status.code().unwrap_or(-1),
        pid,
    ))
}

/// Subprocess_runWithInput(commandLine: String, input: String, timeoutMs: Long)
/// -> SubprocessResult
pub(crate) fn native_subprocess_run_with_input(args: &[Value]) -> Result<Value, String> {
    if args.len() < 3 {
        return Err(
            "Subprocess_runWithInput: expected (commandLine, input, timeoutMs)".to_string(),
        );
    }
    let program = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Subprocess_runWithInput: expected a String command line".to_string()),
    };
    let input = match &args[1] {
        Value::String(s) => s.as_str().to_string(),
        _ => return Err("Subprocess_runWithInput: expected a String input".to_string()),
    };
    let timeout_ms = match &args[2] {
        Value::Long(l) => *l,
        Value::Int(i) => *i as i64,
        _ => return Err("Subprocess_runWithInput: expected an Int/Long timeout".to_string()),
    };
    let mut cmd = shell_command(&program);
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Subprocess_runWithInput: failed to spawn '{}': {}", program, e))?;
    let pid = child.id() as i64;
    use std::io::Write;
    if let Some(mut stdin) = child.stdin.take() {
        // A broken pipe just means the child exited early; its output is
        // still collected below.
        let _ = stdin.write_all(input.as_bytes());
    }
    wait_with_timeout_ms(child, pid, timeout_ms, "Subprocess_runWithInput")
}

/// Subprocess_runWithTimeout(commandLine: String, timeoutMs: Long)
/// -> SubprocessResult
pub(crate) fn native_subprocess_run_with_timeout(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Subprocess_runWithTimeout: expected (commandLine, timeoutMs)".to_string());
    }
    let program = match &args[0] {
        Value::String(s) => s.as_str().to_string(),
        _ => {
            return Err("Subprocess_runWithTimeout: expected a String command line".to_string())
        }
    };
    let timeout_ms = match &args[1] {
        Value::Long(l) => *l,
        Value::Int(i) => *i as i64,
        _ => {
            return Err("Subprocess_runWithTimeout: expected an Int/Long timeout".to_string())
        }
    };
    let mut cmd = shell_command(&program);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let child = cmd
        .spawn()
        .map_err(|e| format!("Subprocess_runWithTimeout: failed to spawn '{}': {}", program, e))?;
    let pid = child.id() as i64;
    wait_with_timeout_ms(child, pid, timeout_ms, "Subprocess_runWithTimeout")
}
