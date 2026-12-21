// Titrate Alpha 0.2 – bytecode virtual machine: system natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use super::NativeContext;
use std::rc::Rc;

pub(crate) fn native_sys_args(args: &[Value]) -> Result<Value, String> {
    // The CLI sets the program arguments (program name + user arguments,
    // excluding the script path) via `set_program_args` before running the VM.
    // Fall back to the process argv minus the executable and script path when
    // the VM is driven directly (e.g. from tests).
    let _ = args;
    let elements: Vec<Value> = if super::get_program_args().is_empty() {
        // Mirror the CLI: argument 0 is the program name, even when no user
        // arguments were supplied (the native backend never calls set_program_args).
        let mut argv: Vec<String> = std::env::args().collect();
        if argv.is_empty() {
            argv.push("trc".to_string());
        }
        argv.into_iter()
            .map(|a| Value::String(Rc::new(a)))
            .collect()
    } else {
        super::get_program_args()
            .into_iter()
            .map(|a| Value::String(Rc::new(a)))
            .collect()
    };
    Ok(Value::Array { elements })
}

pub(crate) fn native_sys_env(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Sys_env: expected 1 argument (key)".to_string());
    }
    match &args[0] {
        Value::String(key) => match std::env::var(key.as_str()) {
            Ok(val) => Ok(Value::String(Rc::new(val))),
            Err(_) => Ok(Value::Null),
        },
        _ => Err("Sys_env: expected String argument".to_string()),
    }
}

pub(crate) fn native_sys_set_env(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Sys_setEnv: expected 2 arguments (key, value)".to_string());
    }
    match (&args[0], &args[1]) {
        (Value::String(key), Value::String(val)) => {
            super::validate_env_key(key, "Sys_setEnv")?;
            std::env::set_var(key.as_str(), val.as_str());
            Ok(Value::Void)
        }
        _ => Err("Sys_setEnv: expected (String, String)".to_string()),
    }
}

pub(crate) fn native_sys_exit(args: &[Value]) -> Result<Value, String> {
    let code = if args.is_empty() {
        0i64
    } else {
        args[0].to_i64().unwrap_or(0)
    };
    std::process::exit(code as i32);
}

pub(crate) fn native_sys_working_dir(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    match std::env::current_dir() {
        Ok(path) => Ok(Value::String(Rc::new(path.to_string_lossy().to_string()))),
        Err(e) => Err(format!("Sys_workingDir: {}", e)),
    }
}

pub(crate) fn native_sys_set_working_dir(args: &[Value]) -> Result<Value, String> {
    let path = match args.first() {
        Some(Value::String(s)) => s.as_str(),
        _ => return Err("Sys_setWorkingDir: expected a string path".to_string()),
    };
    match std::env::set_current_dir(path) {
        Ok(()) => Ok(Value::Void),
        Err(e) => Err(format!("Sys_setWorkingDir: {}", e)),
    }
}

pub(crate) fn native_sys_sleep(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Sys_sleep: expected 1 argument (milliseconds)".to_string());
    }
    let ms = args[0].to_i64().unwrap_or(0);
    let ms = u64::try_from(ms).map_err(|_| "Sys_sleep: negative duration".to_string())?;
    std::thread::sleep(std::time::Duration::from_millis(ms));
    Ok(Value::Void)
}

pub(crate) fn native_env_get(args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Env_get: expected 1 argument (name)".to_string());
    }
    match &args[0] {
        Value::String(name) => match std::env::var(name.as_str()) {
            Ok(val) => Ok(Value::String(Rc::new(val))),
            Err(_) => Ok(Value::Null),
        },
        _ => Err("Env_get: expected String argument".to_string()),
    }
}

pub(crate) fn native_env_set(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Env_set: expected 2 arguments (name, value)".to_string());
    }
    match (&args[0], &args[1]) {
        (Value::String(name), Value::String(val)) => {
            super::validate_env_key(name, "Env_set")?;
            std::env::set_var(name.as_str(), val.as_str());
            Ok(Value::Void)
        }
        _ => Err("Env_set: expected (String, String)".to_string()),
    }
}

pub(crate) fn native_env_vars(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    let elements: Vec<Value> = std::env::vars()
        .map(|(k, v)| Value::String(Rc::new(format!("{}={}", k, v))))
        .collect();
    Ok(Value::Array { elements })
}

pub(crate) fn native_fs_exists_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Fs_exists: expected 1 argument (path)".to_string());
    }
    match &args[0] {
        Value::String(path) => {
            let resolved = super::resolve_path_ctx(ctx, path.as_str());
            Ok(Value::Bool(resolved.exists()))
        }
        _ => Err("Fs_exists: expected String argument".to_string()),
    }
}

pub(crate) fn native_fs_is_file_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Fs_isFile: expected 1 argument (path)".to_string());
    }
    match &args[0] {
        Value::String(path) => {
            let resolved = super::resolve_path_ctx(ctx, path.as_str());
            Ok(Value::Bool(resolved.is_file()))
        }
        _ => Err("Fs_isFile: expected String argument".to_string()),
    }
}

pub(crate) fn native_fs_is_dir_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Fs_isDir: expected 1 argument (path)".to_string());
    }
    match &args[0] {
        Value::String(path) => {
            let resolved = super::resolve_path_ctx(ctx, path.as_str());
            Ok(Value::Bool(resolved.is_dir()))
        }
        _ => Err("Fs_isDir: expected String argument".to_string()),
    }
}

pub(crate) fn native_fs_size_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    if args.is_empty() {
        return Err("Fs_size: expected 1 argument (path)".to_string());
    }
    match &args[0] {
        Value::String(path) => {
            let resolved = super::resolve_path_ctx(ctx, path.as_str());
            match std::fs::metadata(&resolved) {
                Ok(meta) => Ok(Value::Long(meta.len() as i64)),
                Err(e) => Err(format!("Fs_size: {}", e)),
            }
        }
        _ => Err("Fs_size: expected String argument".to_string()),
    }
}

/// Field order of `Fs_stat`'s result array. Keep in sync with `Os.stat` in
/// `lib/tt/sys/Os.tr`.
#[cfg(test)]
pub(crate) const FS_STAT_FIELDS: [&str; 13] = [
    "mode", "uid", "gid", "size", "atime", "mtime", "ctime", "ino", "dev", "nlink",
    "isFile", "isDir", "isSymlink",
];

/// Stat a path as a fixed-order `Value::Long` array (see `FS_STAT_FIELDS`).
///
/// Unix uses the real `MetadataExt` fields. Windows has no POSIX metadata, so
/// uid/gid/ino/dev are 0, nlink is 1, mode is the file-type bits plus a
/// readonly-derived permission (`0o444` readonly, `0o666` writable), and the
/// three timestamps come from the Windows file times converted to Unix
/// seconds (ctime is the creation time, matching CPython on Windows).
pub(crate) fn native_fs_stat_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    let path = match args.first() {
        Some(Value::String(s)) => s.as_str(),
        _ => return Err("Fs_stat: expected a String path".to_string()),
    };
    let resolved = super::resolve_path_ctx(ctx, path);
    let meta = std::fs::metadata(&resolved).map_err(|e| format!("Fs_stat: {}", e))?;
    // metadata() follows symlinks, so ask separately whether the path itself is one.
    let is_symlink = std::fs::symlink_metadata(&resolved)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);

    #[cfg(unix)]
    let (mode, uid, gid, atime, mtime, ctime, ino, dev, nlink) = {
        use std::os::unix::fs::MetadataExt;
        (
            meta.mode() as i64,
            meta.uid() as i64,
            meta.gid() as i64,
            meta.atime(),
            meta.mtime(),
            meta.ctime(),
            meta.ino() as i64,
            meta.dev() as i64,
            meta.nlink() as i64,
        )
    };
    #[cfg(windows)]
    let (mode, uid, gid, atime, mtime, ctime, ino, dev, nlink) = {
        use std::os::windows::fs::MetadataExt;
        // FILETIME is 100ns ticks since 1601-01-01; Unix time starts 11644473600s later.
        fn filetime_to_unix(ticks: u64) -> i64 {
            (ticks / 10_000_000) as i64 - 11_644_473_600
        }
        let type_bits: i64 = if meta.is_dir() {
            0o040000
        } else if meta.is_file() {
            0o100000
        } else {
            0
        };
        let perm_bits: i64 = if meta.permissions().readonly() { 0o444 } else { 0o666 };
        (
            type_bits | perm_bits,
            0,
            0,
            filetime_to_unix(meta.last_access_time()),
            filetime_to_unix(meta.last_write_time()),
            filetime_to_unix(meta.creation_time()),
            0,
            0,
            1,
        )
    };
    #[cfg(not(any(unix, windows)))]
    let (mode, uid, gid, atime, mtime, ctime, ino, dev, nlink) = {
        let type_bits: i64 = if meta.is_dir() {
            0o040000
        } else if meta.is_file() {
            0o100000
        } else {
            0
        };
        let perm_bits: i64 = if meta.permissions().readonly() { 0o444 } else { 0o666 };
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        (type_bits | perm_bits, 0, 0, mtime, mtime, mtime, 0, 0, 1)
    };

    let flag = |b: bool| if b { 1i64 } else { 0 };
    let fields = [
        mode,
        uid,
        gid,
        meta.len() as i64,
        atime,
        mtime,
        ctime,
        ino,
        dev,
        nlink,
        flag(meta.is_file()),
        flag(meta.is_dir()),
        flag(is_symlink),
    ];
    Ok(Value::Array {
        elements: fields.into_iter().map(Value::Long).collect(),
    })
}

/// Permission check: mode 2 = write, 4 = read, 8 (or 1) = execute, 0 = exists.
pub(crate) fn native_fs_access_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    let path = match args.first() {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("Fs_access: expected a String path".to_string()),
    };
    let mode = match args.get(1) {
        Some(Value::Int(m)) => *m,
        Some(Value::Long(m)) => *m as i32,
        _ => 0,
    };
    let resolved = super::resolve_path_ctx(ctx, &path);
    #[cfg(unix)]
    {
        use std::ffi::CString;
        let c_path = match CString::new(resolved.to_string_lossy().as_ref()) {
            Ok(s) => s,
            Err(_) => return Ok(Value::Bool(false)),
        };
        let c_mode = match mode {
            2 => libc::W_OK,
            4 => libc::R_OK,
            8 | 1 => libc::X_OK,
            _ => libc::F_OK,
        };
        // SAFETY: `libc::access` is FFI to POSIX `access(2)`; `c_path` is a
        // valid NUL-terminated CString and `c_mode` is one of F_OK/W_OK/R_OK/X_OK.
        let ret = unsafe { libc::access(c_path.as_ptr(), c_mode) };
        Ok(Value::Bool(ret == 0))
    }
    #[cfg(not(unix))]
    {
        Ok(Value::Bool(windows_access(&resolved, mode)))
    }
}

#[cfg(not(unix))]
fn windows_access(p: &std::path::Path, mode: i32) -> bool {
    match mode {
        2 => p.exists() && std::fs::OpenOptions::new().append(true).open(p).is_ok(),
        // Opening a directory as a file fails on Windows; treat it as readable.
        4 => p.is_dir() || std::fs::File::open(p).is_ok(),
        8 | 1 => p.exists(),
        _ => p.exists(),
    }
}

/// Hidden test: the Windows hidden attribute, or a dot-prefixed name on Unix.
pub(crate) fn native_fs_is_hidden_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    let path = match args.first() {
        Some(Value::String(s)) => s.as_str().to_string(),
        _ => return Err("Fs_isHidden: expected a String path".to_string()),
    };
    let resolved = super::resolve_path_ctx(ctx, &path);
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let hidden = std::fs::metadata(&resolved)
            .map(|m| m.file_attributes() & 0x2 != 0) // FILE_ATTRIBUTE_HIDDEN
            .unwrap_or(false);
        Ok(Value::Bool(hidden))
    }
    #[cfg(not(windows))]
    {
        let name = resolved
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        Ok(Value::Bool(name.starts_with('.') && name != "." && name != ".."))
    }
}

trusted_natives! {
    native_fs_exists => native_fs_exists_ctx,
    native_fs_is_file => native_fs_is_file_ctx,
    native_fs_is_dir => native_fs_is_dir_ctx,
    native_fs_size => native_fs_size_ctx,
    native_fs_stat => native_fs_stat_ctx,
    native_fs_access => native_fs_access_ctx,
    native_fs_is_hidden => native_fs_is_hidden_ctx,
}

pub(crate) fn native_process_id(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::Long(std::process::id() as i64))
}

pub(crate) fn native_process_args(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    let elements: Vec<Value> = std::env::args()
        .map(|a| Value::String(Rc::new(a)))
        .collect();
    Ok(Value::Array { elements })
}

pub(crate) fn native_os_name(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::String(Rc::new(std::env::consts::OS.to_string())))
}

pub(crate) fn native_os_arch(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::String(Rc::new(std::env::consts::ARCH.to_string())))
}

pub(crate) fn native_os_family(args: &[Value]) -> Result<Value, String> {
    let _ = args;
    Ok(Value::String(Rc::new(std::env::consts::FAMILY.to_string())))
}

// ---------------------------------------------------------------------------
// Signal natives – real OS signal handling via the C standard library
// ---------------------------------------------------------------------------

// Flags set by the signal handler; index 0 is unused (signal 0 doesn't exist).
static SIGNAL_RECEIVED: [std::sync::atomic::AtomicBool; 32] =
    [const { std::sync::atomic::AtomicBool::new(false) }; 32];

/// Async-signal-safe handler: just records that a signal was received.
extern "C" fn signal_handler(sig: i32) {
    if sig > 0 && (sig as usize) < SIGNAL_RECEIVED.len() {
        SIGNAL_RECEIVED[sig as usize].store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

// C standard library signal functions (linked on both Unix and Windows).
extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn raise(sig: i32) -> i32;
}

/// Install a signal handler that records received signals. The handler does
/// not invoke Titrate code directly (signal handlers must be async-signal-
/// safe); use Signal_wasReceived to poll for delivery.
pub(crate) fn native_signal_register(args: &[Value]) -> Result<Value, String> {
    let signum = match args.first() {
        Some(Value::Int(s)) => *s,
        Some(Value::Long(s)) => *s as i32,
        _ => return Err("Signal_register: expected a signal number".to_string()),
    };

    if !is_supported_os_signal(signum) {
        // No OS handler for this signal on this platform; the stdlib keeps
        // its own registry, so installation is a no-op here.
        return Ok(Value::Int(0));
    }

    // SIG_ERR is defined as ((_sig_func)-1), i.e. all-ones pointer.
    const SIG_ERR: usize = usize::MAX;

    // SAFETY: `signal` is an extern "C" function from the C standard library.
    // `signum` is an i32 obtained from a Titrate Int/Long value, and
    // `signal_handler` is an `extern "C" fn(i32)` stored in a static and used
    // only as an async-signal-safe flag-setter. The call matches the POSIX
    // `signal(2)` contract: it installs the handler atomically and returns the
    // previous handler (or SIG_ERR on failure, which we check below).
    let prev = unsafe { signal(signum, signal_handler) };
    if prev == SIG_ERR {
        return Err(format!(
            "Signal_register: failed to register handler for signal {}",
            signum
        ));
    }

    Ok(Value::Int(0))
}

/// Whether `sig` is a real OS signal on this platform.
fn is_supported_os_signal(sig: i32) -> bool {
    #[cfg(windows)]
    {
        matches!(sig, 2 | 4 | 8 | 11 | 15 | 21 | 22)
    }
    #[cfg(not(windows))]
    {
        (1..32).contains(&sig)
    }
}

/// Record a signal as received without calling into the C runtime.
fn record_signal(sig: i32) {
    if sig > 0 && (sig as usize) < SIGNAL_RECEIVED.len() {
        SIGNAL_RECEIVED[sig as usize].store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Send a signal to the current process via the C raise() function.
pub(crate) fn native_signal_raise(args: &[Value]) -> Result<Value, String> {
    let signum = match args.first() {
        Some(Value::Int(s)) => *s,
        Some(Value::Long(s)) => *s as i32,
        _ => return Err("Signal_raise: expected a signal number".to_string()),
    };

    // The Windows CRT only accepts SIGINT/SIGILL/SIGFPE/SIGSEGV/SIGTERM/
    // SIGBREAK/SIGABRT. Passing SIGUSR1 (10) invokes the invalid-parameter
    // handler and terminates the process, so record it locally instead.
    if !is_supported_os_signal(signum) {
        record_signal(signum);
        return Ok(Value::Int(0));
    }

    // SAFETY: `raise` is an extern "C" function from the C standard library.
    // `signum` is an i32 derived from a Titrate Int/Long value. The call
    // satisfies the POSIX `raise(2)` contract — it sends the signal to the
    // calling process and returns 0 on success, non-zero on error (checked).
    let rc = unsafe { raise(signum) };
    if rc != 0 {
        return Err(format!("Signal_raise: failed to raise signal {}", signum));
    }

    Ok(Value::Int(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_signal_raise_does_not_call_crt() {
        // Pick a number the host OS cannot deliver: SIGUSR1 (10) on Windows,
        // out-of-range 64 on Unix (where 10 is real SIGBUS and would kill the
        // test process). The native must acknowledge it without raise().
        #[cfg(windows)]
        let signum: i32 = 10;
        #[cfg(not(windows))]
        let signum: i32 = 64;
        assert!(matches!(
            native_signal_raise(&[Value::Int(signum)]),
            Ok(Value::Int(0))
        ));
        #[cfg(windows)]
        assert!(SIGNAL_RECEIVED[10].load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn fs_access_reports_permissions_and_existence() {
        let ctx = NativeContext::trusted();
        let dir = std::env::temp_dir();
        let path = dir.join(format!("titrate_access_{}.txt", std::process::id()));
        std::fs::write(&path, b"x").unwrap();
        let p = Value::String(Rc::new(path.to_string_lossy().to_string()));
        assert!(matches!(native_fs_access_ctx(&ctx, &[p.clone(), Value::Int(4)]), Ok(Value::Bool(true))));
        assert!(matches!(native_fs_access_ctx(&ctx, &[p.clone(), Value::Int(2)]), Ok(Value::Bool(true))));
        assert!(matches!(native_fs_access_ctx(&ctx, &[p.clone(), Value::Int(0)]), Ok(Value::Bool(true))));
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(native_fs_access_ctx(&ctx, &[p.clone(), Value::Int(4)]), Ok(Value::Bool(false))));
    }

    #[test]
    fn fs_stat_reports_file_and_directory_fields() {
        let ctx = NativeContext::trusted();
        let dir = std::env::temp_dir();
        let path = dir.join(format!("titrate_stat_{}.txt", std::process::id()));
        std::fs::write(&path, b"abcd").unwrap();
        let p = Value::String(Rc::new(path.to_string_lossy().to_string()));

        let Value::Array { elements } = native_fs_stat_ctx(&ctx, &[p.clone()]).unwrap() else {
            panic!("Fs_stat must return an array");
        };
        assert_eq!(elements.len(), FS_STAT_FIELDS.len());
        let field = |name: &str| {
            let i = FS_STAT_FIELDS.iter().position(|f| *f == name).unwrap();
            elements[i].to_i64().unwrap()
        };
        assert_eq!(field("size"), 4);
        assert_eq!(field("isFile"), 1);
        assert_eq!(field("isDir"), 0);
        assert_eq!(field("isSymlink"), 0);
        assert!(field("mtime") > 0);
        assert!(field("nlink") >= 1);
        #[cfg(unix)]
        assert_eq!(field("mode") & 0o170000, 0o100000);

        let d = Value::String(Rc::new(dir.to_string_lossy().to_string()));
        let Value::Array { elements } = native_fs_stat_ctx(&ctx, &[d]).unwrap() else {
            panic!("Fs_stat must return an array");
        };
        let is_dir = FS_STAT_FIELDS.iter().position(|f| *f == "isDir").unwrap();
        assert_eq!(elements[is_dir].to_i64().unwrap(), 1);

        std::fs::remove_file(&path).unwrap();
        assert!(native_fs_stat_ctx(&ctx, &[p]).is_err());
    }

    #[test]
    fn fs_is_hidden_detects_dot_files_and_plain_files() {
        let ctx = NativeContext::trusted();
        let dir = std::env::temp_dir();
        let plain = dir.join(format!("titrate_plain_{}.txt", std::process::id()));
        std::fs::write(&plain, b"x").unwrap();
        let plain_val = Value::String(Rc::new(plain.to_string_lossy().to_string()));
        assert!(matches!(native_fs_is_hidden_ctx(&ctx, &[plain_val]), Ok(Value::Bool(false))));
        std::fs::remove_file(&plain).unwrap();
        #[cfg(not(windows))]
        {
            let dot = dir.join(format!(".titrate_dot_{}", std::process::id()));
            std::fs::write(&dot, b"x").unwrap();
            let dot_val = Value::String(Rc::new(dot.to_string_lossy().to_string()));
            assert!(matches!(native_fs_is_hidden_ctx(&ctx, &[dot_val]), Ok(Value::Bool(true))));
            std::fs::remove_file(&dot).unwrap();
        }
    }

    #[test]
    fn supported_signal_numbers_are_platform_specific() {
        #[cfg(windows)]
        {
            assert!(is_supported_os_signal(2));
            assert!(!is_supported_os_signal(10));
        }
        #[cfg(not(windows))]
        {
            assert!(is_supported_os_signal(10));
            assert!(!is_supported_os_signal(0));
        }
    }
}

// ---------------------------------------------------------------------------
// Additional Os natives
// ---------------------------------------------------------------------------

