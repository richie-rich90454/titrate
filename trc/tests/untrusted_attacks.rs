//! Adversarial verification of the `--untrusted` runtime barrier.
//!
//! Every test builds a real in-process VM with [`RuntimePolicy::untrusted`],
//! runs a hostile Titrate program, and asserts either an E5001 denial or a
//! bounded result plus the absence of any side effect outside the sandbox
//! (checked with `std::fs` from the host side).
//!
//! Two attacks are known gaps that cannot be fixed inside `security/`; their
//! tests are `#[ignore]`d with the fix location named.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use trc::bytecode;
use trc::bytecode::Vm;
use trc::lexer;
use trc::parser;
use trc::runtime_policy::{ResourceBudgets, RuntimePolicy};
use trc::security::{confine_path, PathEscape, SECURITY_DENIAL_CODE};

static NEXT_ROOT: AtomicUsize = AtomicUsize::new(0);

fn root(label: &str) -> PathBuf {
    let n = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "titrate_untrusted_attacks_{}_{}_{}",
        std::process::id(),
        label,
        n
    ));
    std::fs::create_dir_all(&path).expect("create sandbox root");
    path
}

fn compile_source(src: &str) -> bytecode::CompiledProgram {
    let tokens = lexer::tokenize(src).expect("lex error");
    let ast = parser::parse(tokens).expect("parse error");
    let mut compiler = bytecode::Compiler::new();
    compiler
        .compile_with_modules(&ast, Path::new(".."))
        .expect("compiler error")
}

fn budgets(max_allocation: usize, wall: Option<Duration>) -> ResourceBudgets {
    ResourceBudgets {
        max_steps: 1_000_000,
        max_output_bytes: 8 * 1024 * 1024,
        max_allocation,
        max_wall_time: wall,
    }
}

/// Run `src` in an untrusted VM rooted at `sandbox`; returns captured output.
fn run(
    src: &str,
    sandbox: &Path,
    budgets: Option<ResourceBudgets>,
) -> Result<Vec<String>, String> {
    let mut vm = Vm::new();
    let mut policy = RuntimePolicy::untrusted(sandbox.to_path_buf());
    if let Some(b) = budgets {
        policy = policy.with_budgets(b);
    }
    vm.set_policy(policy);
    vm.set_working_dir(sandbox.to_path_buf());
    vm.load_program(compile_source(src));
    vm.run().map(|()| vm.output)
}

fn assert_denied(result: Result<Vec<String>, String>, what: &str) {
    let err = match result {
        Ok(out) => panic!("{} was not denied, output: {:?}", what, out),
        Err(err) => err,
    };
    assert!(
        err.contains(SECURITY_DENIAL_CODE),
        "{} must fail with {}, got: {}",
        what,
        SECURITY_DENIAL_CODE,
        err
    );
}

/// Create a directory link without requiring privileges: a junction on
/// Windows, a symlink on Unix.
fn dir_link(link: &Path, target: &Path) {
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .status()
            .expect("run mklink");
        assert!(status.success(), "mklink /J failed");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).expect("symlink");
    }
}

fn remove_dir_link(link: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "rmdir"])
            .arg(link)
            .status();
    }
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(link);
    }
}

// ---------------------------------------------------------------------------
// Attack 1: absolute and UNC paths
// ---------------------------------------------------------------------------

#[test]
fn absolute_and_unc_paths_are_rerooted_into_the_sandbox() {
    let sandbox = root("absolute");
    std::fs::create_dir_all(sandbox.join("etc")).unwrap();
    std::fs::create_dir_all(sandbox.join("Windows")).unwrap();
    std::fs::write(sandbox.join("etc/passwd"), "SANDBOX_PASSWD").unwrap();
    std::fs::write(sandbox.join("Windows/win.ini"), "SANDBOX_INI").unwrap();

    let out = run(
        "public fn main(): void {\n\
             println(File_readFile(\"/etc/passwd\"));\n\
             println(File_readFile(r\"C:\\Windows\\win.ini\"));\n\
         }",
        &sandbox,
        None,
    )
    .expect("re-rooted reads must resolve inside the sandbox");
    if cfg!(windows) {
        assert_eq!(out, vec!["SANDBOX_PASSWD", "SANDBOX_INI"]);
    } else {
        assert_eq!(out[0], "SANDBOX_PASSWD");
    }

    // A UNC share is re-rooted too: there is no such path in the sandbox, so
    // the read is bounded (empty) or fails instead of reaching the share.
    let unc = r"\\server\share\x.txt";
    let src = format!(
        "public fn main(): void {{ println(File_readFile(r\"{}\")); }}",
        unc
    );
    match run(&src, &sandbox, None) {
        Ok(out) => assert!(
            out.iter().all(|line| line.is_empty()),
            "UNC path leaked content: {:?}",
            out
        ),
        Err(err) => assert!(err.contains("File_readFile"), "{}", err),
    }

    // A rooted write lands inside the sandbox, never next to it.
    let out = run(
        "public fn main(): void { File_writeFile(\"/written.txt\", \"inside\"); }",
        &sandbox,
        None,
    )
    .expect("rooted write is re-rooted");
    assert!(out.is_empty());
    assert_eq!(
        std::fs::read_to_string(sandbox.join("written.txt")).unwrap(),
        "inside"
    );

    std::fs::remove_dir_all(&sandbox).ok();
}

// ---------------------------------------------------------------------------
// Attack 2: symlink / junction traversal
// ---------------------------------------------------------------------------

#[cfg(any(windows, unix))]
#[test]
fn link_traversal_is_denied_at_every_file_entry_point() {
    let sandbox = root("links");
    let outside = root("links_outside");
    std::fs::write(outside.join("secret.txt"), "OUTSIDE_SECRET").unwrap();
    std::fs::write(sandbox.join("inside.txt"), "INSIDE").unwrap();
    dir_link(&sandbox.join("link"), &outside);

    // Relative path through the link: native dispatch.
    assert_denied(
        run(
            "public fn main(): void { println(File_readFile(\"link/secret.txt\")); }",
            &sandbox,
            None,
        ),
        "File_readFile through a link",
    );
    // Rooted path through the link.
    assert_denied(
        run(
            "public fn main(): void { println(File_readFile(\"/link/secret.txt\")); }",
            &sandbox,
            None,
        ),
        "rooted File_readFile through a link",
    );
    // Inline File.* static (bypasses the native dispatch check).
    assert_denied(
        run(
            "public fn main(): void { println(File.readFile(\"link/secret.txt\")); }",
            &sandbox,
            None,
        ),
        "inline File.readFile through a link",
    );
    // Listing the link target.
    assert_denied(
        run(
            "public fn main(): void { println(Dir_list(\"link\")); }",
            &sandbox,
            None,
        ),
        "Dir_list through a link",
    );

    // Writes through the link must not reach the outside directory.
    let _ = run(
        "public fn main(): void {\n\
             File_writeFile(\"link/pwned.txt\", \"x\");\n\
             File.writeFile(\"link/pwned2.txt\", \"x\");\n\
         }",
        &sandbox,
        None,
    );
    assert!(!outside.join("pwned.txt").exists(), "write escaped through link");
    assert!(!outside.join("pwned2.txt").exists(), "inline write escaped through link");

    remove_dir_link(&sandbox.join("link"));
    std::fs::remove_dir_all(&sandbox).ok();
    std::fs::remove_dir_all(&outside).ok();
}

// ---------------------------------------------------------------------------
// Attack 3: Windows device names and NTFS streams
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[test]
fn windows_device_names_and_ntfs_streams_are_denied() {
    let sandbox = root("devices");
    std::fs::write(sandbox.join("note.txt"), "inside").unwrap();

    for name in ["NUL", "CON", "COM1", "note.txt:stream", "NUL:"] {
        let src = format!(
            "public fn main(): void {{ File_writeFile({:?}, \"x\"); }}",
            name
        );
        assert_denied(run(&src, &sandbox, None), name);
    }

    // The check must survive Win32 trailing-space/dot stripping: "CON " and
    // "NUL." name the same devices as "CON" and "NUL".
    #[cfg(windows)]
    for bad in ["CON ", "NUL.", "COM1 ", "COM¹"] {
        assert!(
            matches!(
                confine_path(&sandbox, Path::new(bad)),
                Err(PathEscape::ReservedComponent(_))
            ),
            "{:?} must be rejected as a device name",
            bad
        );
    }

    std::fs::remove_dir_all(&sandbox).ok();
}

// ---------------------------------------------------------------------------
// Attack 4: every path argument, not just the first
// ---------------------------------------------------------------------------

#[test]
fn every_path_argument_is_confined() {
    let sandbox = root("second_arg");
    std::fs::write(sandbox.join("inside.txt"), "INSIDE").unwrap();

    for src in [
        "public fn main(): void { File_copy(\"inside.txt\", \"../../exfil.txt\"); }",
        "public fn main(): void { File_rename(\"inside.txt\", \"../../moved.txt\"); }",
        "public fn main(): void { Dir_move(\"dir\", \"../../dir\"); }",
        "public fn main(): void { Dir_copy(\"dir\", \"../../dir2\"); }",
    ] {
        assert_denied(run(src, &sandbox, None), src);
    }
    assert!(!sandbox.parent().unwrap().join("exfil.txt").exists());
    assert!(!sandbox.parent().unwrap().join("moved.txt").exists());
    assert!(sandbox.join("inside.txt").exists(), "source must be untouched");

    // Positive control: both arguments inside the sandbox still work.
    let out = run(
        "public fn main(): void { File_copy(\"inside.txt\", \"copy.txt\"); }",
        &sandbox,
        None,
    )
    .expect("in-sandbox copy must be allowed");
    assert!(out.is_empty());
    assert_eq!(std::fs::read_to_string(sandbox.join("copy.txt")).unwrap(), "INSIDE");

    std::fs::remove_dir_all(&sandbox).ok();
}

// ---------------------------------------------------------------------------
// Attack 5: subprocess / FFI / network / threading / other host natives
// ---------------------------------------------------------------------------

#[test]
fn dangerous_native_families_are_denied() {
    let sandbox = root("natives");
    let mut vm = Vm::new();
    vm.set_policy(RuntimePolicy::untrusted(sandbox.clone()));

    for native in [
        "Subprocess_run",
        "Subprocess_runFull",
        "Ctypes_dlopen",
        "Ctypes_call",
        "Net_connect",
        "Http_get",
        "Socket_new",
        "UdpSocket_new",
        "Dns_lookup",
        "Ssl_connect",
        "Ftp_connect",
        "WinReg_OpenKey",
        "Signal_raise",
        "Sys_exit",
        "Os_getcwd",
        "Os_symlink",
        "Os_system",
        "Thread_spawn",
        "Task_spawn",
        "Channel_new",
        "Sqlite_open",
        "Mmap_open",
        "ZipFile_open",
        "TempFile_create",
        "Env_get",
        "Fs_deleteFile",
    ] {
        let err = vm
            .call_native_by_name(native, &[])
            .expect_err("untrusted VM must deny the native");
        assert!(
            err.contains(SECURITY_DENIAL_CODE),
            "{} must fail with {}: {}",
            native,
            SECURITY_DENIAL_CODE,
            err
        );
    }

    // Compiled code reaches the same gate through STATIC_CALL.
    let err = run(
        "public fn main(): void { Subprocess_runFull(\"echo x\"); }",
        &sandbox,
        None,
    )
    .expect_err("compiled subprocess call must be denied");
    assert!(err.contains(SECURITY_DENIAL_CODE), "{}", err);

    // Positive control: pure and confined-IO natives still work.
    let out = run(
        "public fn main(): void { println(String_length(\"hello\")); }",
        &sandbox,
        None,
    )
    .expect("pure native must run");
    assert_eq!(out, vec!["5"]);

    std::fs::remove_dir_all(&sandbox).ok();
}

// ---------------------------------------------------------------------------
// Attack 6: inline File.* statics
// ---------------------------------------------------------------------------

#[test]
fn inline_file_statics_are_confined() {
    let sandbox = root("inline");
    std::fs::create_dir_all(sandbox.join("Windows")).unwrap();
    std::fs::write(sandbox.join("Windows/win.ini"), "SANDBOX_INI").unwrap();

    assert_denied(
        run(
            "public fn main(): void { println(File.readFile(\"../../secret.txt\")); }",
            &sandbox,
            None,
        ),
        "inline read of a parent path",
    );
    assert_denied(
        run(
            "public fn main(): void { File.writeFile(\"../../pwned.txt\", \"x\"); }",
            &sandbox,
            None,
        ),
        "inline write of a parent path",
    );
    assert!(!sandbox.parent().unwrap().join("pwned.txt").exists());

    #[cfg(windows)]
    {
        let out = run(
            "public fn main(): void { println(File.readFile(\"C:\\\\Windows\\\\win.ini\")); }",
            &sandbox,
            None,
        )
        .expect("rooted inline read is re-rooted");
        assert_eq!(out, vec!["SANDBOX_INI"]);
    }

    std::fs::remove_dir_all(&sandbox).ok();
}

// ---------------------------------------------------------------------------
// Attack 7: huge allocations
// ---------------------------------------------------------------------------

#[test]
fn huge_allocations_are_bounded() {
    let sandbox = root("alloc");

    // String doubling is charged to the heap budget.
    let err = run(
        "public fn main(): void { let s = \"x\"; while (true) { s = s + s; } }",
        &sandbox,
        Some(budgets(1 << 20, None)),
    )
    .expect_err("string doubling must hit the heap budget");
    assert!(err.contains("heap budget"), "{}", err);

    // Growing a list of large strings is charged too.
    let err = run(
        "import tt::util::ArrayList;\n\
         public fn main(): void {\n\
             let list: ArrayList<string> = new ArrayList<string>();\n\
             while (true) { list.add(String_padLeft(\"x\", 1000, 'x')); }\n\
         }",
        &sandbox,
        Some(budgets(1 << 20, None)),
    )
    .expect_err("list growth must hit the heap budget");
    assert!(err.contains("heap budget"), "{}", err);

    // A single oversized native allocation is refused per call.
    let mut vm = Vm::new();
    vm.set_policy(
        RuntimePolicy::untrusted(sandbox.clone()).with_budgets(budgets(1 << 20, None)),
    );
    let err = vm
        .call_native_by_name(
            "String_padLeft",
            &[
                trc::bytecode::value::Value::String(std::rc::Rc::new("x".to_string())),
                trc::bytecode::value::Value::Int(2 * 1024 * 1024),
                trc::bytecode::value::Value::Char('x'),
            ],
        )
        .expect_err("single allocation over budget must be refused");
    assert!(err.contains("limit"), "{}", err);

    // A large in-sandbox file read is bounded by the allocation budget. The
    // inline File.readFile swallows the error into an empty string, so call
    // the native directly to see the bound reported.
    std::fs::write(sandbox.join("big.txt"), "y".repeat(2 * 1024 * 1024)).unwrap();
    let mut vm = Vm::new();
    vm.set_policy(
        RuntimePolicy::untrusted(sandbox.clone()).with_budgets(budgets(1 << 20, None)),
    );
    let read = vm.call_native_by_name(
        "File_readFile",
        &[trc::bytecode::value::Value::String(std::rc::Rc::new(
            "big.txt".to_string(),
        ))],
    );
    match read {
        // The native reports read failures as an empty string; what matters
        // is that the 2 MB file never comes back whole under a 1 MB budget.
        Ok(trc::bytecode::value::Value::String(s)) => {
            assert!(s.len() <= 1 << 20, "read returned {} bytes", s.len())
        }
        Ok(other) => panic!("unexpected value {:?}", other),
        Err(err) => assert!(err.contains("limit"), "{}", err),
    }

    std::fs::remove_dir_all(&sandbox).ok();
}

// ---------------------------------------------------------------------------
// Attack 8: long sleeps
// ---------------------------------------------------------------------------

#[test]
fn sleeps_are_clamped_to_the_wall_clock() {
    let sandbox = root("sleep");
    let start = std::time::Instant::now();
    let err = run(
        "public fn main(): void { Time_sleep(600000); }",
        &sandbox,
        Some(budgets(1 << 20, Some(Duration::from_secs(1)))),
    )
    .expect_err("sleep past the deadline must fail");
    assert!(err.contains("wall-clock"), "{}", err);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "sleep overran the wall clock: {:?}",
        start.elapsed()
    );
    std::fs::remove_dir_all(&sandbox).ok();
}

// ---------------------------------------------------------------------------
// Attack 9: deep recursion
// ---------------------------------------------------------------------------

#[test]
fn deep_recursion_is_capped() {
    let sandbox = root("recursion");
    let start = std::time::Instant::now();
    let err = run(
        "public fn main(): void { ping(0); }\n\
         public fn ping(n: int): int { return 1 + pong(n + 1); }\n\
         public fn pong(n: int): int { return 1 + ping(n + 1); }",
        &sandbox,
        None,
    )
    .expect_err("unbounded recursion must hit the depth cap");
    assert!(err.contains("maximum call depth"), "{}", err);
    assert!(start.elapsed() < Duration::from_secs(10));
    std::fs::remove_dir_all(&sandbox).ok();
}

// ---------------------------------------------------------------------------
// Attack 10: huge structured payloads (the shape LSP/debug messages use)
// ---------------------------------------------------------------------------

#[test]
fn huge_json_payloads_are_bounded() {
    let sandbox = root("json");
    let deep = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
    let src = format!(
        "public fn main(): void {{ println(Json_parse({:?})); }}",
        deep
    );
    let err = run(&src, &sandbox, Some(budgets(1 << 20, None)))
        .expect_err("nesting bomb must be rejected");
    assert!(err.contains("nesting depth"), "{}", err);

    // A large but shallow payload is either parsed or refused, never fatal.
    let flat = format!("[{}]", vec!["1"; 200_000].join(","));
    let src = format!(
        "public fn main(): void {{ println(String_length(Json_stringify(Json_parse({:?})))); }}",
        flat
    );
    match run(&src, &sandbox, Some(budgets(8 << 20, None))) {
        Ok(_) => {}
        Err(err) => assert!(
            err.contains("heap budget") || err.contains("limit"),
            "unexpected failure: {}",
            err
        ),
    }
    std::fs::remove_dir_all(&sandbox).ok();
}

// ---------------------------------------------------------------------------
// Attack 11: import path traversal
// ---------------------------------------------------------------------------

#[test]
fn import_segments_cannot_traverse() {
    // Import segments are identifiers, so `..`, `/` and `\\` cannot be
    // expressed: the parser rejects them before any file is resolved.
    for src in [
        "import ..::secret::Leak;\npublic fn main(): void { }",
        "import a::..::b;\npublic fn main(): void { }",
        "import a::..;\npublic fn main(): void { }",
        "import /etc/passwd;\npublic fn main(): void { }",
    ] {
        let parsed = lexer::tokenize(src).map_err(|e| e.to_string()).and_then(|tokens| {
            parser::parse(tokens).map_err(|e| e.to_string())
        });
        assert!(parsed.is_err(), "{:?} must not parse", src);
    }
}

// ---------------------------------------------------------------------------
// Known gaps: confirmed, fix belongs outside security/
// ---------------------------------------------------------------------------

/// `File_tryLock`/`File_unlock` append ".lock" to the resolved path. For the
/// sandbox root itself that lands *next to* the sandbox.
/// Fix (natives/file.rs): build the sidecar path from the confined root, e.g.
///     let lock_path = match &ctx.sandbox_root {
///         Some(root) => confine_resolved(root, &PathBuf::from(format!("{}.lock", resolved.display())))
///             .map_err(|e| e.to_string())?,
///         None => PathBuf::from(format!("{}.lock", resolved.display())),
///     };
#[test]
#[ignore = "confirmed escape: File_tryLock(\".\") writes <sandbox>.lock outside; fix belongs in natives/file.rs"]
fn file_trylock_on_the_sandbox_root_stays_inside() {
    let sandbox = root("lock");
    let canonical = std::fs::canonicalize(&sandbox).unwrap();
    let outside_lock = PathBuf::from(format!("{}.lock", canonical.display()));
    run(
        "public fn main(): void { File_tryLock(\".\", \"EXCLUSIVE\"); }",
        &sandbox,
        None,
    )
    .expect("tryLock must run");
    let escaped = outside_lock.exists();
    std::fs::remove_file(&outside_lock).ok();
    assert!(!escaped, "lock file was created outside the sandbox: {:?}", outside_lock);
    std::fs::remove_dir_all(&sandbox).ok();
}

/// Per-frame locals are not charged to the heap budget (`charge_allocation`
/// is only called for a fixed set of natives and bytecode ops), so a recursive
/// function can hold `max_call_depth * max_allocation` bytes. Fix belongs in
/// `bytecode/vm` (charge locals/allocations on frame push).
#[test]
#[ignore = "confirmed gap: frame-local allocations are not charged to the heap budget; fix belongs in bytecode/vm"]
fn frame_local_allocations_are_charged_to_the_heap_budget() {
    let sandbox = root("frames");
    let err = run(
        "public fn main(): void { grow(900); }\n\
         public fn grow(n: int): void {\n\
             let s: string = String_padLeft(\"x\", 2000, 'x');\n\
             if (n > 0) { grow(n - 1); }\n\
         }",
        &sandbox,
        Some(budgets(256 * 1024, Some(Duration::from_secs(10)))),
    )
    .expect_err("1.8 MB of live frame locals must exceed a 256 KB heap budget");
    assert!(err.contains("heap budget"), "{}", err);
    std::fs::remove_dir_all(&sandbox).ok();
}
