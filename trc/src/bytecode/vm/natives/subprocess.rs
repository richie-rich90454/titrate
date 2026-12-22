// Titrate Alpha 0.2 – bytecode virtual machine: subprocess natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use std::collections::HashMap;
use std::process::{Child, ExitStatus, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex as StdMutex};

// Stream sentinels shared with lib/tt/subprocess/Subprocess.tr.
const STDIO_PIPE: i64 = -1;
const STDIO_DEVNULL: i64 = -3;
const STDIO_INHERIT: i64 = -4;

// ---------------------------------------------------------------------------
// Platform exit status
// ---------------------------------------------------------------------------

/// A process exit status following CPython's `Popen.returncode` convention:
/// a normal exit is its code, and a signal death on Unix is the negative
/// signal number. On Windows the OS exit code is reported as an unsigned
/// 32-bit value, exactly as CPython does.
#[derive(Clone, Copy)]
struct ExitInfo {
    returncode: i64,
    exited: bool,
    signaled: bool,
    signal: i32,
    code: i32,
}

impl ExitInfo {
    fn timeout() -> Self {
        ExitInfo { returncode: -1, exited: false, signaled: false, signal: 0, code: -1 }
    }
}

fn exit_info(status: ExitStatus) -> ExitInfo {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return ExitInfo {
                returncode: -(signal as i64),
                exited: false,
                signaled: true,
                signal,
                code: 0,
            };
        }
    }
    let code = status.code().unwrap_or(-1);
    #[cfg(windows)]
    let returncode = (code as u32) as i64;
    #[cfg(not(windows))]
    let returncode = code as i64;
    ExitInfo { returncode, exited: true, signaled: false, signal: 0, code }
}

/// The status object returned by `Subprocess_popenWait(handle, timeout, 1)`.
fn exit_info_value(info: ExitInfo) -> Value {
    let mut fields = HashMap::new();
    fields.insert("returncode".to_string(), Value::Long(info.returncode));
    fields.insert("exited".to_string(), Value::Bool(info.exited));
    fields.insert("signaled".to_string(), Value::Bool(info.signaled));
    fields.insert("signal".to_string(), Value::Int(info.signal));
    fields.insert("exitedCode".to_string(), Value::Int(info.code));
    Value::ClassInstance {
        class_name: Rc::new("ProcessStatus".to_string()),
        fields: Rc::new(std::cell::RefCell::new(fields)),
        vtable: Rc::new(HashMap::new()),
    }
}

// ---------------------------------------------------------------------------
// Live process registry for Popen-style control (spawn without waiting)
// ---------------------------------------------------------------------------

/// A live child owned by the registry. stdout/stderr are drained by reader
/// threads into shared buffers (and mirrored to files when the caller asks),
/// so a chatty child can never block on a full pipe.
struct PopenHandle {
    child: Child,
    pid: i64,
    stdin: Option<std::process::ChildStdin>,
    stdout_thread: Option<std::thread::JoinHandle<()>>,
    stderr_thread: Option<std::thread::JoinHandle<()>>,
    exit: Option<ExitInfo>,
}

static POPEN_REGISTRY: LazyLock<StdMutex<HashMap<i64, PopenHandle>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static POPEN_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

fn popen_handle(args: &[Value], name: &str) -> Result<i64, String> {
    match args.first() {
        Some(Value::Long(h)) => Ok(*h),
        Some(Value::Int(h)) => Ok(*h as i64),
        _ => Err(format!("{}: expected an Int/Long handle", name)),
    }
}

fn join_popen_readers(handle: &mut PopenHandle) {
    if let Some(thread) = handle.stdout_thread.take() {
        let _ = thread.join();
    }
    if let Some(thread) = handle.stderr_thread.take() {
        let _ = thread.join();
    }
}

/// Drain one child pipe into `sink` and, when `file` is set, mirror the bytes
/// there so the .tr reader object can read output while the child still runs.
fn pump_popen_pipe<R: std::io::Read>(
    mut pipe: R,
    sink: Arc<StdMutex<Vec<u8>>>,
    mut file: Option<std::fs::File>,
) {
    use std::io::Write;
    let mut buf = [0u8; 8192];
    let mut total = 0usize;
    loop {
        match pipe.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let take = n.min(super::MAX_IO_BYTES.saturating_sub(total));
                if take > 0 {
                    if let Ok(mut sink) = sink.lock() {
                        sink.extend_from_slice(&buf[..take]);
                    }
                    if let Some(file) = file.as_mut() {
                        let _ = file.write_all(&buf[..take]);
                        let _ = file.flush();
                    }
                    total += take;
                }
            }
            Err(_) => break,
        }
    }
}

/// Subprocess_popenSpawn(commandLine: String,
///     [stdoutPath: String], [stderrPath: String],
///     [initialInput: String], [keepStdinOpen: Int],
///     [cwd: String], [env: HashMap],
///     [stdoutMode: Int], [stderrMode: Int], [stdinMode: Int]) -> Long handle
///
/// Starts the command through the platform shell and keeps the child alive in
/// a registry so later natives can inspect, signal, or reap it.
///
/// Each stream mode is one of PIPE (-1, the default), DEVNULL (-3, discard) or
/// INHERIT (-4). Piped stdout/stderr are drained by reader threads; when a
/// path is also given the drained bytes are mirrored to that file so the .tr
/// reader object can read output while the child runs. `initialInput` is
/// written to a piped stdin, and stdin stays open only when `keepStdinOpen` is
/// non-zero. `cwd` (non-empty) sets the child's working directory and `env`
/// entries are merged into the inherited environment.
pub(crate) fn native_subprocess_popen_spawn(args: &[Value]) -> Result<Value, String> {
    let program = match args.first() {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("Subprocess_popenSpawn: expected a String command line".to_string()),
    };
    let out_path = match args.get(1) {
        Some(Value::String(s)) => Some(s.as_str().to_string()),
        _ => None,
    };
    let err_path = match args.get(2) {
        Some(Value::String(s)) => Some(s.as_str().to_string()),
        _ => None,
    };
    let initial_input = match args.get(3) {
        Some(Value::String(s)) => Some(s.as_str().to_string()),
        _ => None,
    };
    let keep_stdin = match args.get(4) {
        Some(Value::Int(i)) => *i != 0,
        Some(Value::Long(l)) => *l != 0,
        Some(Value::Bool(b)) => *b,
        _ => false,
    };
    let cwd = match args.get(5) {
        Some(Value::String(s)) if !s.is_empty() => Some(s.as_str().to_string()),
        _ => None,
    };
    let env = match args.get(6) {
        Some(value) if !matches!(value, Value::Null | Value::Void) => Some(env_pairs(value)?),
        _ => None,
    };
    let stdout_mode = args.get(7).and_then(|v| v.to_i64()).unwrap_or(STDIO_PIPE);
    let stderr_mode = args.get(8).and_then(|v| v.to_i64()).unwrap_or(STDIO_PIPE);
    let want_stdin = out_path.is_some() || initial_input.is_some();
    let stdin_mode = args
        .get(9)
        .and_then(|v| v.to_i64())
        .unwrap_or(if want_stdin { STDIO_PIPE } else { STDIO_INHERIT });

    let mut cmd = shell_command(&program);
    cmd.stdin(stdio_mode(stdin_mode));
    cmd.stdout(stdio_mode(stdout_mode));
    cmd.stderr(stdio_mode(stderr_mode));
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    if let Some(pairs) = env {
        // Entries are merged into the inherited environment; CPython replaces it.
        for (key, value) in pairs {
            cmd.env(key, value);
        }
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Subprocess_popenSpawn: failed to spawn '{}': {}", program, e))?;
    let pid = child.id() as i64;

    let stdout_pipe = if is_pipe(stdout_mode) { child.stdout.take() } else { None };
    let stderr_pipe = if is_pipe(stderr_mode) { child.stderr.take() } else { None };
    let stdout = Arc::new(StdMutex::new(Vec::new()));
    let stderr = Arc::new(StdMutex::new(Vec::new()));
    let stdout_file = if is_pipe(stdout_mode) {
        out_path.as_deref().and_then(|path| std::fs::File::create(path).ok())
    } else {
        None
    };
    let stderr_file = if is_pipe(stderr_mode) {
        err_path.as_deref().and_then(|path| std::fs::File::create(path).ok())
    } else {
        None
    };
    let stdout_thread = stdout_pipe.map(|pipe| {
        let sink = Arc::clone(&stdout);
        std::thread::spawn(move || pump_popen_pipe(pipe, sink, stdout_file))
    });
    let stderr_thread = stderr_pipe.map(|pipe| {
        let sink = Arc::clone(&stderr);
        std::thread::spawn(move || pump_popen_pipe(pipe, sink, stderr_file))
    });

    let mut stdin = child.stdin.take();
    if let Some(input) = initial_input {
        use std::io::Write;
        if let Some(stdin) = stdin.as_mut() {
            let _ = stdin.write_all(input.as_bytes());
            let _ = stdin.flush();
        }
    }
    if !keep_stdin || !is_pipe(stdin_mode) {
        stdin = None;
    }

    let handle = POPEN_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let mut registry = super::lock_registry(&POPEN_REGISTRY)?;
    registry.insert(
        handle,
        PopenHandle {
            child,
            pid,
            stdin,
            stdout_thread,
            stderr_thread,
            exit: None,
        },
    );
    Ok(Value::Long(handle))
}

fn is_pipe(mode: i64) -> bool {
    mode != STDIO_DEVNULL && mode != STDIO_INHERIT
}

fn stdio_mode(mode: i64) -> Stdio {
    match mode {
        STDIO_DEVNULL => Stdio::null(),
        STDIO_INHERIT => Stdio::inherit(),
        _ => Stdio::piped(),
    }
}

fn value_as_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.as_str().to_string()),
        Value::Null => None,
        other => Some(other.display_string()),
    }
}

/// Read a Titrate HashMap as (key, value) string pairs. The bytecode VM stores
/// maps as a ClassInstance with `_keys`/`_values` arrays, sometimes wrapped in a
/// stdlib HashMap's `map` field; the LLVM bridge marshals them as pair arrays.
fn env_pairs(value: &Value) -> Result<Vec<(String, String)>, String> {
    match value {
        Value::ClassInstance { fields, .. } => {
            let fields = fields.borrow();
            if let (Some(Value::Array { elements: keys }), Some(Value::Array { elements: values })) =
                (fields.get("_keys"), fields.get("_values"))
            {
                let mut pairs = Vec::with_capacity(keys.len());
                for (key, val) in keys.iter().zip(values.iter()) {
                    let key = value_as_string(key)
                        .ok_or_else(|| "Subprocess_popenSpawn: env key is null".to_string())?;
                    let val = value_as_string(val).unwrap_or_default();
                    pairs.push((key, val));
                }
                return Ok(pairs);
            }
            if let Some(inner) = fields.get("map").cloned() {
                drop(fields);
                return env_pairs(&inner);
            }
            Err("Subprocess_popenSpawn: env map has no _keys/_values fields".to_string())
        }
        Value::Array { elements } => {
            let mut pairs = Vec::with_capacity(elements.len());
            for pair in elements {
                if let Value::Array { elements } = pair {
                    if elements.len() == 2 {
                        if let Some(key) = value_as_string(&elements[0]) {
                            pairs.push((key, value_as_string(&elements[1]).unwrap_or_default()));
                        }
                    }
                }
            }
            Ok(pairs)
        }
        other => Err(format!("Subprocess_popenSpawn: expected a HashMap env, got {:?}", other)),
    }
}

/// Subprocess_popenPid(handle: Long) -> Int
///
/// Returns the OS process id for a live handle, or 0 when it is unknown.
pub(crate) fn native_subprocess_popen_pid(args: &[Value]) -> Result<Value, String> {
    let handle = popen_handle(args, "Subprocess_popenPid")?;
    let registry = super::lock_registry(&POPEN_REGISTRY)?;
    match registry.get(&handle) {
        Some(entry) => Ok(Value::Int(entry.pid as i32)),
        None => Ok(Value::Int(0)),
    }
}

/// Subprocess_popenRunning(handle: Long) -> Bool
///
/// True while the child exists and has not exited.
pub(crate) fn native_subprocess_popen_running(args: &[Value]) -> Result<Value, String> {
    let handle = popen_handle(args, "Subprocess_popenRunning")?;
    let mut registry = super::lock_registry(&POPEN_REGISTRY)?;
    let entry = match registry.get_mut(&handle) {
        Some(entry) => entry,
        None => return Ok(Value::Bool(false)),
    };
    if entry.exit.is_some() {
        return Ok(Value::Bool(false));
    }
    match entry.child.try_wait() {
        Ok(Some(status)) => {
            entry.exit = Some(exit_info(status));
            Ok(Value::Bool(false))
        }
        Ok(None) => Ok(Value::Bool(true)),
        Err(_) => Ok(Value::Bool(false)),
    }
}

/// Subprocess_popenSignal(handle: Long, signal: Int, [data: String]) -> Int
///
/// Signals the live child: a positive signal goes to the OS (only through the
/// registry's child, so pid 0 or a recycled pid can never be targeted), 0 is a
/// liveness check. Two sentinels reuse the handle for stdin: -1 writes `data`
/// to the child's stdin (returns the byte count), -2 closes it. Returns 0 on
/// success and -1 for an unknown handle or failed operation.
pub(crate) fn native_subprocess_popen_signal(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Subprocess_popenSignal: expected (handle, signal)".to_string());
    }
    let handle = popen_handle(args, "Subprocess_popenSignal")?;
    let sig = args[1].to_i64().unwrap_or(0) as i32;
    let mut registry = super::lock_registry(&POPEN_REGISTRY)?;
    let entry = match registry.get_mut(&handle) {
        Some(entry) => entry,
        None => return Ok(Value::Int(-1)),
    };
    if sig == -2 {
        entry.stdin = None;
        return Ok(Value::Null);
    }
    if sig == -1 {
        let data = match args.get(2) {
            Some(Value::String(s)) => s.as_str().to_string(),
            _ => return Err("Subprocess_popenSignal: stdin write needs a String".to_string()),
        };
        use std::io::Write;
        let stdin = match entry.stdin.as_mut() {
            Some(stdin) => stdin,
            None => return Ok(Value::Int(-1)),
        };
        return match stdin
            .write_all(data.as_bytes())
            .and_then(|_| stdin.flush())
        {
            Ok(_) => Ok(Value::Int(data.len() as i32)),
            Err(_) => Ok(Value::Int(-1)),
        };
    }
    if entry.exit.is_some() || matches!(entry.child.try_wait(), Ok(Some(_))) {
        return Ok(Value::Int(-1));
    }
    #[cfg(unix)]
    let ok = sig == 0 || unsafe { libc::kill(entry.pid as libc::pid_t, sig) } == 0;
    #[cfg(not(unix))]
    let ok = sig == 0 || entry.child.kill().is_ok();
    Ok(Value::Int(if ok { 0 } else { -1 }))
}

/// Subprocess_popenWait(handle: Long, timeoutMs: Long, [wantStatus: Int])
/// -> Int exit code, or a ProcessStatus object when wantStatus is non-zero
///
/// Closes stdin, reaps the child, and joins the output readers. After the
/// timeout the child is killed (a timeout returns -1). An unknown handle also
/// returns -1.
///
/// The exit code follows CPython's `Popen.returncode`: a normal exit is its
/// code, a Unix signal death is the negative signal, and a Windows exit code
/// is reported as an unsigned 32-bit value. The status object carries that
/// `returncode` (Long) plus `exited`, `signaled`, `signal`, and `exitedCode`.
pub(crate) fn native_subprocess_popen_wait(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Subprocess_popenWait: expected (handle, timeoutMs)".to_string());
    }
    let handle = popen_handle(args, "Subprocess_popenWait")?;
    let timeout_ms = args[1].to_i64().unwrap_or(-1);
    let want_status = args.get(2).map(|v| v.is_truthy()).unwrap_or(false);
    let mut entry = {
        let mut registry = super::lock_registry(&POPEN_REGISTRY)?;
        match registry.remove(&handle) {
            Some(entry) => entry,
            None => return Ok(if want_status { exit_info_value(ExitInfo::timeout()) } else { Value::Int(-1) }),
        }
    };
    entry.stdin = None;
    let result = wait_popen(&mut entry, timeout_ms, "Subprocess_popenWait");
    join_popen_readers(&mut entry);
    let info = result?;
    Ok(if want_status {
        exit_info_value(info)
    } else {
        Value::Int(info.returncode as i32)
    })
}

fn wait_popen(entry: &mut PopenHandle, timeout_ms: i64, what: &str) -> Result<ExitInfo, String> {
    if let Some(info) = entry.exit {
        return Ok(info);
    }
    let deadline = if timeout_ms < 0 {
        None
    } else {
        Some(std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64))
    };
    loop {
        match entry.child.try_wait() {
            Ok(Some(status)) => {
                let info = exit_info(status);
                entry.exit = Some(info);
                return Ok(info);
            }
            Ok(None) => {
                if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                    let _ = entry.child.kill();
                    let _ = entry.child.wait();
                    let info = ExitInfo::timeout();
                    entry.exit = Some(info);
                    return Ok(info);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(e) => {
                let _ = entry.child.kill();
                let _ = entry.child.wait();
                return Err(format!("{}: failed to wait for pid {}: {}", what, entry.pid, e));
            }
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
        class_name: Rc::new("SubprocessResult".to_string()),
        fields: Rc::new(std::cell::RefCell::new(fields)),
        vtable: Rc::new(HashMap::new()),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> String {
        static SEQ: AtomicI64 = AtomicI64::new(0);
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let mut path = std::env::temp_dir();
        path.push(format!("titrate_popen_{}_{}_{}.{}", std::process::id(), n, nanos, tag));
        path.to_string_lossy().to_string()
    }

    fn spawn_live(command: &str, out: &str, err: &str) -> i64 {
        let value = native_subprocess_popen_spawn(&[
            Value::String(Rc::new(command.to_string())),
            Value::String(Rc::new(out.to_string())),
            Value::String(Rc::new(err.to_string())),
            Value::String(Rc::new(String::new())),
            Value::Int(1),
        ])
        .expect("spawn should succeed");
        match value {
            Value::Long(handle) => handle,
            other => panic!("expected a Long handle, got {:?}", other),
        }
    }

    fn pid_of(handle: i64) -> i32 {
        match native_subprocess_popen_pid(&[Value::Long(handle)]).unwrap() {
            Value::Int(pid) => pid,
            other => panic!("expected an Int pid, got {:?}", other),
        }
    }

    fn is_running(handle: i64) -> bool {
        match native_subprocess_popen_running(&[Value::Long(handle)]).unwrap() {
            Value::Bool(running) => running,
            other => panic!("expected a Bool, got {:?}", other),
        }
    }

    fn wait_for(handle: i64, timeout_ms: i64) -> i32 {
        match native_subprocess_popen_wait(&[Value::Long(handle), Value::Long(timeout_ms)]).unwrap()
        {
            Value::Int(code) => code,
            other => panic!("expected an Int exit code, got {:?}", other),
        }
    }

    fn read(path: &str) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn exit_info_reports_normal_exit() {
        let status = if cfg!(windows) {
            std::process::Command::new("cmd").args(["/C", "exit 3"]).status()
        } else {
            std::process::Command::new("sh").args(["-c", "exit 3"]).status()
        }
        .expect("child should run");
        let info = exit_info(status);
        assert!(info.exited);
        assert!(!info.signaled);
        assert_eq!(info.signal, 0);
        assert_eq!(info.code, 3);
        assert_eq!(info.returncode, 3);
    }

    #[cfg(unix)]
    #[test]
    fn exit_info_reports_signal_as_negative() {
        use std::os::unix::process::ExitStatusExt;
        let info = exit_info(ExitStatus::from_raw(9));
        assert!(info.signaled);
        assert!(!info.exited);
        assert_eq!(info.signal, 9);
        assert_eq!(info.returncode, -9);
    }

    #[cfg(windows)]
    #[test]
    fn exit_info_reports_windows_code_as_unsigned() {
        use std::os::windows::process::ExitStatusExt;
        let info = exit_info(ExitStatus::from_raw(0xC000_013A));
        assert!(info.exited);
        assert!(!info.signaled);
        assert_eq!(info.returncode, 0xC000_013A_u32 as i64);
    }

    #[test]
    fn env_pairs_reads_class_backed_map() {
        let mut fields = HashMap::new();
        fields.insert(
            "_keys".to_string(),
            Value::Array { elements: vec![Value::String(Rc::new("A".to_string()))] },
        );
        fields.insert(
            "_values".to_string(),
            Value::Array { elements: vec![Value::String(Rc::new("1".to_string()))] },
        );
        let map = Value::ClassInstance {
            class_name: Rc::new("HashMap".to_string()),
            fields: Rc::new(std::cell::RefCell::new(fields)),
            vtable: Rc::new(HashMap::new()),
        };
        assert_eq!(env_pairs(&map).unwrap(), vec![("A".to_string(), "1".to_string())]);
    }

    #[test]
    fn popen_live_child_polls_then_prints() {
        let (command, expected) = if cfg!(windows) {
            ("ping -n 2 127.0.0.1 >NUL & echo done", "done")
        } else {
            ("sleep 0.6; echo done", "done")
        };
        let out = temp_path("out");
        let err = temp_path("err");
        let handle = spawn_live(command, &out, &err);

        assert!(pid_of(handle) > 0, "pid should be positive while the child runs");
        assert!(is_running(handle), "the sleeping child should still be running");

        let code = wait_for(handle, -1);
        assert_eq!(code, 0, "echo should exit cleanly");
        let captured = read(&out);
        assert!(captured.contains(expected), "captured stdout was {:?}", captured);
        let _ = std::fs::remove_file(&out);
        let _ = std::fs::remove_file(&err);
    }

    #[test]
    fn popen_killed_child_reports_non_zero_exit() {
        let command = if cfg!(windows) {
            "ping -n 3 127.0.0.1 >NUL & echo done"
        } else {
            "sleep 2; echo done"
        };
        let out = temp_path("out");
        let err = temp_path("err");
        let handle = spawn_live(command, &out, &err);

        assert!(pid_of(handle) > 0);
        assert!(is_running(handle));
        let signaled = native_subprocess_popen_signal(&[Value::Long(handle), Value::Int(9)]).unwrap();
        assert_eq!(signaled, Value::Int(0), "kill should be delivered");

        let code = wait_for(handle, 5000);
        assert_ne!(code, 0, "a killed child must not report a zero exit");
        let _ = std::fs::remove_file(&out);
        let _ = std::fs::remove_file(&err);
    }

    #[test]
    fn popen_stdin_is_delivered() {
        let command = if cfg!(windows) { "sort" } else { "cat" };
        let out = temp_path("out");
        let err = temp_path("err");
        let handle = spawn_live(command, &out, &err);
        let written =
            native_subprocess_popen_signal(&[
                Value::Long(handle),
                Value::Int(-1),
                Value::String(Rc::new("hello-from-stdin\n".to_string())),
            ])
            .unwrap();
        assert!(matches!(written, Value::Int(n) if n > 0), "stdin write should report bytes");
        native_subprocess_popen_signal(&[Value::Long(handle), Value::Int(-2)]).unwrap();
        let _ = wait_for(handle, 5000);
        let captured = read(&out);
        assert!(captured.contains("hello-from-stdin"), "captured stdout was {:?}", captured);
        let _ = std::fs::remove_file(&out);
        let _ = std::fs::remove_file(&err);
    }
}
