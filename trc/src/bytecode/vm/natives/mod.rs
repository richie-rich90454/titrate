// Titrate Alpha 0.2 – bytecode virtual machine: native function modules
// Precision in every step – richie-rich90454, 2026

use crate::runtime_policy::RuntimePolicy;
use crate::bytecode::value::Value;

// Generate the legacy one-argument entry points used by the native registry.
// The real implementations take an explicit per-VM NativeContext.
macro_rules! trusted_natives {
    ($($plain:ident => $ctx_fn:ident,)*) => {
        $(
            pub(crate) fn $plain(args: &[Value]) -> Result<Value, String> {
                $ctx_fn(&NativeContext::trusted(), args)
            }
        )*
    };
}

pub mod builtins;
pub mod file;
pub mod path;
pub mod directory;
pub mod system;
pub mod system_os;
pub mod system_containers;
pub mod net;
pub mod websocket;
pub(crate) mod ftp;
pub(crate) mod graphics_audio;
pub(crate) mod graphics_audio_ext;

pub mod time;
pub mod regex;
pub mod math;
pub mod random;
pub mod slice;
pub mod json;
pub mod string;
pub mod hash;
pub mod encoding;
pub mod subprocess;
pub mod tempfile;
pub mod thread;
pub mod task;
pub mod channel;
pub mod mutex;
pub mod condvar;
pub mod semaphore;
pub mod atomic;
pub mod socket;
pub mod ssl;
pub mod sqlite;
pub mod mmap;
pub mod zlib;
pub mod lzma;
pub mod lz4;
pub mod zstd;
pub mod zip;
pub mod tar;
pub mod cryptoext;
pub mod multiprocessing;
pub mod ctypes;
pub mod platform;
pub mod os_unix;
pub mod structext;

mod lookup;

pub use lookup::lookup_builtin_native;

// ---------------------------------------------------------------------------
// Thread-local working directory for path resolution in native functions
// ---------------------------------------------------------------------------

use std::cell::RefCell;
use std::io::Read;
use std::sync::{Mutex as StdMutex, MutexGuard};

/// Cap for a single native read/decompression, both to bound memory and to
/// make hostile input fail with an error instead of exhausting the process.
pub(crate) const MAX_IO_BYTES: usize = 512 * 1024 * 1024;

/// Convert a signed count into a bounded length, rejecting negative values.
pub fn checked_len(n: i64, what: &str) -> Result<usize, String> {
    match usize::try_from(n) {
        Ok(v) if v <= effective_io_limit() => Ok(v),
        Ok(_) => Err(format!(
            "{}: size {} exceeds the {} byte limit",
            what, n, effective_io_limit()
        )),
        Err(_) => Err(format!("{}: negative size {}", what, n)),
    }
}

/// Read at most `MAX_IO_BYTES` from `reader`, failing instead of growing
/// without bound when the input is larger.
pub(crate) fn read_bounded<R: Read>(reader: R, what: &str) -> Result<Vec<u8>, String> {
    check_wall_deadline(what)?;
    let limit = effective_io_limit();
    let mut bytes = Vec::new();
    let mut limited = reader.take(limit as u64 + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {}", what, e))?;
    if bytes.len() > limit {
        return Err(format!(
            "{}: output exceeds the {} byte limit",
            what, limit
        ));
    }
    Ok(bytes)
}

/// Bounded length check using an explicit per-VM allocation budget.
pub fn checked_len_ctx(ctx: &NativeContext, n: i64, what: &str) -> Result<usize, String> {
    match usize::try_from(n) {
        Ok(v) if v <= ctx_io_limit(ctx) => Ok(v),
        Ok(_) => Err(format!(
            "{}: size {} exceeds the {} byte limit",
            what, n, ctx_io_limit(ctx)
        )),
        Err(_) => Err(format!("{}: negative size {}", what, n)),
    }
}

/// Read at most the per-VM allocation budget from `reader`.
pub(crate) fn read_bounded_ctx<R: Read>(
    ctx: &NativeContext,
    reader: R,
    what: &str,
) -> Result<Vec<u8>, String> {
    check_wall_deadline(what)?;
    let limit = ctx_io_limit(ctx);
    let mut bytes = Vec::new();
    let mut limited = reader.take(limit as u64 + 1);
    limited
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {}", what, e))?;
    if bytes.len() > limit {
        return Err(format!(
            "{}: output exceeds the {} byte limit",
            what, limit
        ));
    }
    Ok(bytes)
}

/// Lock a global registry, turning a poisoned lock into an error instead of a
/// panic. The guard is recovered so the poisoned state stays inspectable.
pub(crate) fn lock_registry<T>(mutex: &StdMutex<T>) -> Result<MutexGuard<'_, T>, String> {
    match mutex.lock() {
        Ok(guard) => Ok(guard),
        Err(poisoned) => {
            let guard = poisoned.into_inner();
            drop(guard);
            Err("internal state lock is poisoned".to_string())
        }
    }
}

/// Recover a guard even when a lock is poisoned, for helpers that cannot return
/// an error. A panic while the lock was held may have left the value
/// half-updated, so a poisoned guard is reset to `Default` instead of reused.
/// Only the Windows registry module and its unit test need this; gating it
/// keeps non-Windows clippy `-D warnings` clean.
#[cfg(any(windows, test))]
pub(crate) fn lock_registry_recover<T: Default>(mutex: &StdMutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            *guard = T::default();
            guard
        }
    }
}

thread_local! {
    static WORKING_DIR: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
    static PROGRAM_ARGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    // Legacy state for callers that invoke the one-argument helpers directly.
    // VM-dispatched natives use NativeContext instead, so separate VMs on one
    // thread cannot overwrite each other's confinement.
    static SANDBOX_ROOT: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
    static ALLOCATION_BUDGET: RefCell<usize> = const { RefCell::new(MAX_IO_BYTES) };
    // Runtime kind of builtin containers that crossed the native ABI, keyed by
    // handle id (class-backed) or backing-store pointer (array-backed).
    // 1 = ArrayList, 2 = HashMap. Lets `value is ArrayList` be unambiguous.
    static CONTAINER_KINDS: RefCell<std::collections::HashMap<usize, u8>> =
        RefCell::new(std::collections::HashMap::new());
    // Wall-clock deadline of the running VM, so a blocking native (a sleep)
    // can be clamped to the remaining budget.
    static WALL_DEADLINE: RefCell<Option<std::time::Instant>> = const { RefCell::new(None) };
}

/// Record the wall-clock deadline of the running VM (or clear it).
pub fn set_wall_deadline(deadline: Option<std::time::Instant>) {
    WALL_DEADLINE.with(|d| {
        *d.borrow_mut() = deadline;
    });
}

/// Wall-clock deadline of the running VM, if any.
pub fn wall_deadline() -> Option<std::time::Instant> {
    WALL_DEADLINE.with(|d| *d.borrow())
}

/// Fail before blocking when the run's wall-clock deadline is already spent.
/// A blocking native (a read from a pipe or stdin) cannot be interrupted once
/// it starts, so this is checked before each blocking call instead.
pub(crate) fn check_wall_deadline(what: &str) -> Result<(), String> {
    if let Some(deadline) = wall_deadline() {
        if std::time::Instant::now() >= deadline {
            return Err(format!("{}: wall-clock limit exceeded", what));
        }
    }
    Ok(())
}

/// Record the runtime kind of a container (1 = list, 2 = map) under `word`.
pub fn register_container(kind: u8, word: usize) {
    if kind != 0 {
        CONTAINER_KINDS.with(|k| {
            k.borrow_mut().insert(word, kind);
        });
    }
}

/// Runtime kind of the container registered under `word`: 0 unknown, 1 list,
/// 2 map.
pub fn container_kind(word: usize) -> u8 {
    if word == 0 {
        return 0;
    }
    CONTAINER_KINDS.with(|k| k.borrow().get(&word).copied().unwrap_or(0))
}

fn container_word(arg: &Value) -> usize {
    match arg {
        Value::Long(n) => *n as usize,
        Value::Int(n) => *n as usize,
        _ => 0,
    }
}

/// Container_kind(len: long, data: long) -> int
///
/// Class-backed containers carry their handle id in `len` and a type tag in
/// `data`; array-backed containers carry the element count in `len` and the
/// backing store in `data`. A handle id arrives already resolved to the class
/// instance (TV_LONG decoding looks handles up), so its class name decides the
/// kind; otherwise the registry is keyed by the pointer-like word.
pub(crate) fn native_container_kind(args: &[Value]) -> Result<Value, String> {
    let mut kind: u8 = 0;
    for arg in args.iter().take(2) {
        let word = match arg {
            Value::ClassInstance { class_name, .. } => {
                if class_name.starts_with("HashMap") {
                    kind = 2;
                } else if class_name.starts_with("ArrayList") {
                    kind = 1;
                }
                continue;
            }
            other => container_word(other),
        };
        let found = container_kind(word);
        if found != 0 {
            kind = found;
        }
    }
    Ok(Value::Int(kind as i32))
}

/// Container_tag(kind: long, word: long) -> int
///
/// Records the runtime kind of a container under `word` (a handle id or
/// backing-store pointer) so later `is ArrayList`/`is HashMap` checks do not
/// have to guess from the slot shape. Returns 0.
pub(crate) fn native_container_tag(args: &[Value]) -> Result<Value, String> {
    let kind = match args.first() {
        Some(Value::Long(n)) => *n as u8,
        Some(Value::Int(n)) => *n as u8,
        _ => 0,
    };
    let word = args.get(1).map(container_word).unwrap_or(0);
    register_container(kind, word);
    Ok(Value::Int(0))
}

/// Per-VM confinement state passed explicitly to native path/allocation helpers.
#[derive(Clone, Debug)]
pub struct NativeContext {
    pub sandbox_root: Option<std::path::PathBuf>,
    pub allocation_budget: usize,
}

impl NativeContext {
    /// Unrestricted context for direct calls that are not tied to a VM.
    pub fn trusted() -> Self {
        Self {
            sandbox_root: None,
            allocation_budget: MAX_IO_BYTES,
        }
    }

    pub(crate) fn from_policy(policy: &RuntimePolicy) -> Self {
        Self {
            sandbox_root: policy.sandbox_root().map(|p| p.to_path_buf()),
            allocation_budget: policy.budgets().max_allocation.min(MAX_IO_BYTES),
        }
    }
}

/// A native implementation that receives the calling VM's confinement context.
pub(crate) type ContextNativeFn = fn(&NativeContext, &[Value]) -> Result<Value, String>;

/// Install the sandbox root used by the legacy one-argument helpers. `None`
/// restores trusted, unrestricted resolution.
pub fn set_sandbox_root(root: Option<std::path::PathBuf>) {
    SANDBOX_ROOT.with(|sr| {
        *sr.borrow_mut() = root;
    });
}

/// Set the per-allocation byte budget used by the legacy one-argument helpers.
pub fn set_allocation_budget(bytes: usize) {
    ALLOCATION_BUDGET.with(|b| {
        *b.borrow_mut() = bytes;
    });
}

fn effective_io_limit() -> usize {
    ALLOCATION_BUDGET.with(|b| (*b.borrow()).min(MAX_IO_BYTES))
}

fn ctx_io_limit(ctx: &NativeContext) -> usize {
    ctx.allocation_budget.min(MAX_IO_BYTES)
}

/// Set the thread-local working directory used by native path resolution.
/// Called by the VM when `set_working_dir` is invoked.
pub fn set_native_working_dir(dir: Option<std::path::PathBuf>) {
    WORKING_DIR.with(|wd| {
        *wd.borrow_mut() = dir;
    });
}

/// Set the thread-local program arguments exposed to scripts via `Sys_args`.
/// `args[0]` is the program name; the remaining entries are the user-supplied
/// arguments (the script path itself is excluded).
pub fn set_program_args(args: Vec<String>) {
    PROGRAM_ARGS.with(|pa| {
        *pa.borrow_mut() = args;
    });
}

/// Return the current program arguments (`[program_name, user_args...]`).
pub fn get_program_args() -> Vec<String> {
    PROGRAM_ARGS.with(|pa| pa.borrow().clone())
}

/// Natives that touch paths or allocate memory use the caller's VM context
/// instead of thread-local policy state. Registration resolves the context
/// implementation by name so the legacy one-argument registry stays intact.
pub(crate) fn context_native_by_name(name: &str) -> Option<ContextNativeFn> {
    Some(match name {
        "File_open" => file::native_file_open_ctx,
        "File_readFile" => file::native_file_read_ctx,
        "File_writeFile" => file::native_file_write_ctx,
        "File_append" => file::native_file_append_ctx,
        "File_readChunk" => file::native_file_read_chunk_ctx,
        "File_readLines" => file::native_file_read_lines_ctx,
        "File_readLine" => file::native_file_read_line_ctx,
        "File_write" => file::native_file_write_content_ctx,
        "File_seek" => file::native_file_seek_ctx,
        "File_tell" => file::native_file_tell_ctx,
        "File_readBytes" => file::native_file_read_bytes_ctx,
        "File_writeBytes" => file::native_file_write_bytes_ctx,
        "File_lastModified" => file::native_file_last_modified_ctx,
        "File_setModified" => file::native_file_set_modified_ctx,
        "File_size" => file::native_file_size_ctx,
        "File_truncate" => file::native_file_truncate_ctx,
        "File_copy" => file::native_file_copy_ctx,
        "File_delete" => file::native_file_delete_ctx,
        "File_rename" => file::native_file_rename_ctx,
        "File_tryLock" => file::native_file_try_lock_ctx,
        "File_unlock" => file::native_file_unlock_ctx,
        "File_exists" => file::native_file_exists_ctx,
        "Path_exists" => path::native_path_exists_ctx,
        "Path_isFile" => path::native_path_is_file_ctx,
        "Path_isDir" => path::native_path_is_dir_ctx,
        "Path_isSymlink" => path::native_path_is_symlink_ctx,
        "Dir_list" => directory::native_dir_list_ctx,
        "Dir_create" => directory::native_dir_create_ctx,
        "Dir_remove" => directory::native_dir_remove_ctx,
        "Dir_removeTree" => directory::native_dir_remove_tree_ctx,
        "Dir_walk" => directory::native_dir_walk_ctx,
        "Dir_copy" => directory::native_dir_copy_ctx,
        "Dir_move" => directory::native_dir_move_ctx,
        "Fs_exists" => system::native_fs_exists_ctx,
        "Fs_isFile" => system::native_fs_is_file_ctx,
        "Fs_isDir" => system::native_fs_is_dir_ctx,
        "Fs_size" => system::native_fs_size_ctx,
        "Os_urandom" => system_os::native_os_urandom_ctx,
        "Os_scandir" => system_os::native_os_scandir_ctx,
        "Os_renames" => system_os::native_os_renames_ctx,
        "Os_replace" => system_os::native_os_replace_ctx,
        "Os_link" => system_os::native_os_link_ctx,
        "Os_utime" => system_os::native_os_utime_ctx,
        "Os_lstat" => system_os::native_os_lstat_ctx,
        "Os_access" => system_os::native_os_access_ctx,
        "Fs_totalSpace" => system_os::native_fs_total_space_ctx,
        "Fs_freeSpace" => system_os::native_fs_free_space_ctx,
        "Sqlite_open" => sqlite::native_sqlite_open_ctx,
        "Sqlite_backup" => sqlite::native_sqlite_backup_ctx,
        "Mmap_open" => mmap::native_mmap_open_ctx,
        "ZipFile_open" => zip::native_zipfile_open_ctx,
        "ZipFile_readEntry" => zip::native_zipfile_read_entry_ctx,
        "ZipFile_extractAll" => zip::native_zipfile_extract_all_ctx,
        "ZipWriter_open" => zip::native_zipwriter_open_ctx,
        "Socket_recv" => socket::native_socket_recv_ctx,
        "UdpSocket_recvFrom" => socket::native_udp_socket_recv_from_ctx,
        "Hash_shake128" => hash::native_hash_shake128_ctx,
        "Hash_shake256" => hash::native_hash_shake256_ctx,
        "Http_get" => net::native_http_get_ctx,
        "Http_post" => net::native_http_post_ctx,
        "Http_put" => net::native_http_put_ctx,
        "Http_delete" => net::native_http_delete_ctx,
        "Http_patch" => net::native_http_patch_ctx,
        "Http_head" => net::native_http_head_ctx,
        "Net_receive" => net::native_net_receive_ctx,
        "String_padLeft" => string::native_string_pad_left_ctx,
        "String_padRight" => string::native_string_pad_right_ctx,
        "Ssl_recv" => ssl::native_ssl_recv_ctx,
        "Ftp_readData" => ftp::native_ftp_read_data_ctx,
        "Zlib_compress" => zlib::native_zlib_compress_ctx,
        "Zlib_decompress" => zlib::native_zlib_decompress_ctx,
        "Gzip_compress" => zlib::native_gzip_compress_ctx,
        "Gzip_decompress" => zlib::native_gzip_decompress_ctx,
        "Lzma_compress" => lzma::native_lzma_compress_ctx,
        "Lzma_decompress" => lzma::native_lzma_decompress_ctx,
        "Lz4_frameDecompress" => lz4::native_lz4_frame_decompress_ctx,
        "Zstd_decompress" => zstd::native_zstd_decompress_ctx,
        "Zstd_decompressWithDict" => zstd::native_zstd_decompress_with_dict_ctx,
        _ => return None,
    })
}

#[cfg(test)]
mod safety_tests {
    use crate::bytecode::value::Value;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    fn s(text: &str) -> Value {
        Value::String(Rc::new(text.to_string()))
    }

    fn text(value: Value) -> String {
        match value {
            Value::String(s) => s.to_string(),
            _ => panic!("expected a String value"),
        }
    }

    #[test]
    fn bounded_lengths_and_reads() {
        assert_eq!(super::checked_len(5, "test").unwrap(), 5);
        assert!(super::checked_len(-1, "test").is_err());
        assert!(super::checked_len(super::MAX_IO_BYTES as i64 + 1, "test").is_err());
        assert_eq!(super::read_bounded(&b"abc"[..], "test").unwrap(), b"abc");
    }

    #[test]
    fn negative_lengths_are_rejected() {
        let negative = Value::Long(-1);
        assert!(super::file::native_file_read_chunk(
            &[s("missing"), Value::Long(0), negative.clone()]
        )
        .is_err());
        assert!(super::file::native_file_read_bytes(&[s("missing"), negative.clone()]).is_err());
        assert!(super::hash::native_hash_shake128(&[s("x"), negative.clone()]).is_err());
        assert!(super::hash::native_hash_shake256(&[s("x"), negative.clone()]).is_err());
        assert!(super::string::native_string_pad_left(
            &[s("x"), negative.clone(), Value::Char(' ')]
        )
        .is_err());
        assert!(super::string::native_string_pad_right(
            &[s("x"), negative.clone(), Value::Char(' ')]
        )
        .is_err());
        assert!(super::system_os::native_os_urandom(std::slice::from_ref(&negative)).is_err());
        assert!(super::ssl::native_ssl_recv(&[Value::Long(1), negative.clone()]).is_err());
        assert!(super::socket::native_socket_recv(&[Value::Long(1), negative.clone()]).is_err());
        assert!(super::ftp::native_ftp_read_data(&[Value::Long(1), negative.clone()]).is_err());
        assert!(super::net::native_net_receive(&[Value::Int(0), negative]).is_err());
    }

    #[test]
    fn unicode_hex_input_is_rejected_without_panicking() {
        assert!(super::encoding::native_hex_decode(&[s("\u{e9}")]).is_err());
        assert!(matches!(
            super::file::native_file_write_bytes(&[s("unused"), s("\u{e9}\u{e9}")]),
            Ok(Value::ResultErr(_))
        ));
        assert_eq!(text(super::encoding::native_hex_decode(&[s("41")]).unwrap()), "A");
    }

    #[test]
    fn json_depth_is_bounded() {
        let deep = format!("{}1{}", "[".repeat(300), "]".repeat(300));
        assert!(super::json::native_json_parse(&[s(&deep)]).is_err());
        let shallow = format!("{}1{}", "[".repeat(10), "]".repeat(10));
        assert!(super::json::native_json_parse(&[s(&shallow)]).is_ok());
    }

    #[test]
    fn json_stringify_rejects_cycles_and_escapes_controls() {
        let fields = Rc::new(RefCell::new(HashMap::new()));
        let node = Value::ClassInstance {
            class_name: Rc::new("Node".to_string()),
            fields: fields.clone(),
            vtable: Rc::new(HashMap::new()),
        };
        fields.borrow_mut().insert("self".to_string(), node.clone());
        assert!(super::json::native_json_stringify(&[node]).is_err());

        let escaped = super::json::native_json_stringify(&[s("a\u{08}b\u{0c}c\u{01}")]).unwrap();
        assert_eq!(text(escaped), "\"a\\bb\\fc\\u0001\"");
    }

    #[test]
    fn json_stringify_depth_is_bounded() {
        let mut value = Value::Int(1);
        for _ in 0..300 {
            value = Value::Array {
                elements: vec![value],
            };
        }
        assert!(super::json::native_json_stringify(&[value]).is_err());
    }

    #[test]
    fn http_configuration_is_applied() {
        assert!(super::net::native_http_set_timeout(&[Value::Long(-1)]).is_err());
        assert!(super::net::native_http_set_timeout(&[Value::Long(100)]).is_ok());
        assert!(super::net::native_http_set_follow_redirects(&[Value::Bool(false)]).is_ok());
        let _ = super::net::native_http_set_timeout(&[Value::Long(30_000)]);
        let _ = super::net::native_http_set_follow_redirects(&[Value::Bool(true)]);
    }

    #[test]
    fn math_random_is_in_unit_interval() {
        for _ in 0..8 {
            match super::math::native_math_random(&[]).unwrap() {
                Value::Double(v) => assert!((0.0..1.0).contains(&v)),
                _ => panic!("expected a Double value"),
            }
        }
    }

    #[test]
    fn poisoned_lock_is_reported_and_reset() {
        let lock = Arc::new(Mutex::new(7));
        let worker_lock = lock.clone();
        let _ = std::thread::spawn(move || {
            let _guard = worker_lock.lock().unwrap();
            panic!("poison the lock");
        })
        .join();

        assert!(super::lock_registry(&lock).is_err());
        assert_eq!(*super::lock_registry_recover(&lock), 0);
    }

    #[test]
    fn poisoned_registry_is_reset_not_reused() {
        let registry = Arc::new(Mutex::new(HashMap::from([(1i64, "key1".to_string())])));
        let worker_registry = registry.clone();
        let _ = std::thread::spawn(move || {
            let _guard = worker_registry.lock().unwrap();
            panic!("poison while mutating the registry");
        })
        .join();

        assert!(super::lock_registry(&registry).is_err());
        assert!(super::lock_registry_recover(&registry).is_empty());
    }
}

/// Reject environment variable names that would make `std::env` panic.
// The public path/env helpers below intentionally follow the test module; they
// are part of the native context API, not test-only code.
#[allow(clippy::items_after_test_module)]
pub fn validate_env_key(key: &str, op: &str) -> Result<(), String> {
    if key.is_empty() || key.contains('=') || key.contains('\0') {
        return Err(format!("{}: invalid environment variable name", op));
    }
    Ok(())
}

/// Resolve a path using the thread-local working directory. When a sandbox root
/// is installed (untrusted mode), the result is confined under it: absolute
/// paths are re-rooted so they cannot address the host filesystem, and `..`
/// traversal cannot escape. Without a root, resolution is unrestricted.
pub fn resolve_path(path: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(path);
    let resolved = if p.is_absolute() {
        p.to_path_buf()
    } else {
        WORKING_DIR.with(|wd| match wd.borrow().as_ref() {
            Some(dir) => dir.join(path),
            None => p.to_path_buf(),
        })
    };
    SANDBOX_ROOT.with(|sr| match sr.borrow().as_ref() {
        Some(root) => confine_request(resolved, root, p.has_root()),
        None => resolved,
    })
}

/// Resolve a path using the calling VM's context. Confinement is applied from
/// `ctx.sandbox_root`, never from thread-local state.
pub fn resolve_path_ctx(ctx: &NativeContext, path: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(path);
    let resolved = if p.is_absolute() {
        p.to_path_buf()
    } else {
        WORKING_DIR.with(|wd| match wd.borrow().as_ref() {
            Some(dir) => dir.join(path),
            None => p.to_path_buf(),
        })
    };
    match ctx.sandbox_root.as_ref() {
        Some(root) => confine_request(resolved, root, p.has_root()),
        None => resolved,
    }
}

/// Apply sandbox confinement to a request that has already been resolved
/// against the working directory.
///
/// Rooted requests are re-rooted lexically, matching the path checker's
/// historical behavior. Relative requests are canonicalized inside the root
/// with [`crate::security::path::confine_resolved`], so the path actually
/// opened is the same one a canonical check approved: a link swapped in after
/// the check cannot redirect the open outside the sandbox. If the root itself
/// cannot be canonicalized, the lexical confinement is kept (it still cannot
/// escape the root prefix); any other resolution failure fails closed.
fn confine_request(
    path: std::path::PathBuf,
    root: &std::path::Path,
    rooted: bool,
) -> std::path::PathBuf {
    let lexical = confine_to_root(path, root);
    if rooted {
        return lexical;
    }
    match crate::security::path::confine_resolved(root, &lexical) {
        Ok(canonical) => canonical,
        Err(crate::security::path::PathEscape::InvalidRoot) => lexical,
        Err(_) => denied_path(root),
    }
}

/// A path that no filesystem call can succeed on, used to fail closed when a
/// request resolves outside the sandbox.
fn denied_path(root: &std::path::Path) -> std::path::PathBuf {
    #[cfg(windows)]
    {
        // Angle brackets are invalid in every Windows file name.
        root.join("<>")
    }
    #[cfg(not(windows))]
    {
        // A NUL byte makes every Unix filesystem call fail with EINVAL.
        root.join("\u{0}")
    }
}

pub(crate) fn confine_to_root(
    path: std::path::PathBuf,
    root: &std::path::Path,
) -> std::path::PathBuf {
    use std::path::Component;

    let root = if root.is_absolute() {
        root.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(root)
    };
    let root = normalize_path(&root);
    let path = normalize_path(&path);
    if path.starts_with(&root) {
        return path;
    }
    // Re-root absolute paths and drop parent traversal so neither can escape.
    let mut confined = root;
    for component in path.components() {
        if let Component::Normal(part) = component {
            confined.push(part);
        }
    }
    confined
}

fn normalize_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;

    let mut out = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

