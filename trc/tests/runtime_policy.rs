use std::path::PathBuf;

use trc::bytecode;
use trc::bytecode::vm::natives;
use trc::lexer;
use trc::parser;
use trc::runtime_policy::{
    ResourceBudgets, RuntimePolicy, DEFAULT_MAX_CALL_DEPTH, UNTRUSTED_MAX_CALL_DEPTH,
};
use trc::security::{classify_native, Capability};

fn compile_source(src: &str) -> bytecode::CompiledProgram {
    let tokens = lexer::tokenize(src).expect("lex error");
    let ast = parser::parse(tokens).expect("parse error");
    let mut compiler = bytecode::Compiler::new();
    compiler
        .compile_with_modules(&ast, std::path::Path::new(".."))
        .expect("compiler error")
}

fn sandbox() -> PathBuf {
    std::env::current_dir().expect("current dir")
}

// Denied families, shared by the direct policy check and the compiled-program
// checks so the two cannot drift apart.
const DANGEROUS_NATIVES: &[&str] = &[
    "Ctypes_dlopen",
    "Ctypes_call",
    "Subprocess_run",
    "Process_spawn",
    "Signal_raise",
    "Os_kill",
    "Sys_exit",
    "Net_connect",
    "Http_get",
    "Socket_new",
    "UdpSocket_new",
    "Ws_connect",
    "Tcp_connect",
    "Dns_lookup",
    "Ssl_connect",
    "Ftp_connect",
    "WinReg_OpenKey",
];

#[test]
fn untrusted_denies_dangerous_natives_trusted_allows() {
    let untrusted = RuntimePolicy::untrusted(sandbox());
    for &name in DANGEROUS_NATIVES {
        assert!(!untrusted.allows_native(name), "{} must be denied", name);
    }
    let trusted = RuntimePolicy::trusted();
    for &name in DANGEROUS_NATIVES {
        assert!(trusted.allows_native(name), "{} must be allowed", name);
    }
    assert!(untrusted.allows_native("println"));
    assert!(untrusted.allows_native("Math_sqrt"));
}

#[test]
fn untrusted_denies_websocket_and_transport_natives() {
    let untrusted = RuntimePolicy::untrusted(sandbox());
    for name in [
        "Ws_connect",
        "Ws_send",
        "WebSocket_open",
        "Tcp_connect",
        "Udp_send",
        "Dns_lookup",
    ] {
        assert_eq!(classify_native(name), Capability::Network, "{}", name);
        assert!(!untrusted.allows_native(name), "{} must be denied", name);
    }
    let trusted = RuntimePolicy::trusted();
    for name in ["Ws_connect", "Tcp_connect", "Dns_lookup"] {
        assert!(trusted.allows_native(name), "{} must be allowed", name);
    }
}

#[test]
fn mutating_file_natives_are_classified_as_writes() {
    for name in [
        "File_copy",
        "File_rename",
        "File_writeFile",
        "File_append",
        "File_truncate",
        "Dir_create",
        "Dir_remove",
        "Dir_move",
    ] {
        assert_eq!(
            classify_native(name),
            Capability::FileSystemWrite,
            "{}",
            name
        );
    }
    assert_eq!(classify_native("File_readFile"), Capability::FileSystemRead);
    // The positive allowlist still lets confined filesystem work run.
    let untrusted = RuntimePolicy::untrusted(sandbox());
    assert!(untrusted.allows_native("File_readFile"));
    assert!(untrusted.allows_native("File_writeFile"));
}

#[test]
fn unknown_natives_are_not_callable_untrusted() {
    assert_eq!(classify_native("Host_mystery"), Capability::Ffi);
    assert!(!RuntimePolicy::untrusted(sandbox()).allows_native("Host_mystery"));
}

#[test]
fn call_depth_is_policy_driven() {
    assert_eq!(
        RuntimePolicy::trusted().max_call_depth(),
        DEFAULT_MAX_CALL_DEPTH
    );
    let untrusted = RuntimePolicy::untrusted(sandbox());
    assert_eq!(untrusted.max_call_depth(), UNTRUSTED_MAX_CALL_DEPTH);
    assert!(untrusted.max_call_depth() < DEFAULT_MAX_CALL_DEPTH);
    assert_eq!(untrusted.with_max_call_depth(64).max_call_depth(), 64);
}

#[test]
fn depth_budget_stops_runaway_recursion() {
    let mut vm = bytecode::Vm::new();
    let policy = RuntimePolicy::untrusted(sandbox()).with_max_call_depth(64);
    vm.set_policy(policy.clone());
    // The VM does not read the policy depth yet; apply it the way the VM
    // wiring will (see the follow-up in the security model docs).
    vm.set_max_call_depth(policy.max_call_depth());
    vm.load_program(compile_source(
        "public fn main(): void { recurse(0); }\n\
         public fn recurse(n: int): int { return 1 + recurse(n + 1); }",
    ));
    let err = vm.run().expect_err("depth cap must stop runaway recursion");
    assert!(err.contains("call depth"), "unexpected error: {}", err);
}


#[test]
fn vm_blocks_denied_native_dispatch() {
    let mut vm = bytecode::Vm::new();
    vm.set_policy(RuntimePolicy::untrusted(sandbox()));
    let err = vm
        .call_native_by_name("Net_connect", &[])
        .expect_err("network native must be denied");
    assert!(err.contains("denied"), "unexpected error: {}", err);

    let mut trusted = bytecode::Vm::new();
    let err = trusted
        .call_native_by_name("Net_connect", &[])
        .expect_err("native still fails on bad arguments");
    assert!(!err.contains("denied"), "trusted VM must not gate the native");
}

#[test]
fn untrusted_confines_paths_trusted_does_not() {
    let root = sandbox().join("sandbox");
    natives::set_native_working_dir(None);

    natives::set_sandbox_root(Some(root.clone()));
    let absolute = natives::resolve_path("/etc/passwd");
    assert!(absolute.starts_with(&root), "absolute path escaped: {:?}", absolute);
    assert_ne!(absolute, PathBuf::from("/etc/passwd"));
    let traversal = natives::resolve_path("../../etc/passwd");
    assert!(traversal.starts_with(&root), "traversal escaped: {:?}", traversal);

    natives::set_sandbox_root(None);
    assert_eq!(
        natives::resolve_path("/etc/passwd"),
        PathBuf::from("/etc/passwd")
    );
}

#[test]
fn untrusted_step_cap_is_fatal() {
    let mut vm = bytecode::Vm::new();
    vm.set_policy(RuntimePolicy::untrusted(sandbox()));
    vm.load_program(compile_source(
        "public fn main(): void { try { while (true) { } } catch (e: string) { io::println(\"caught\"); } }",
    ));
    let err = vm.run().expect_err("step cap must stop the program");
    assert!(err.contains("step limit"), "unexpected error: {}", err);
    assert!(!vm.output.iter().any(|line| line.contains("caught")));
}

#[test]
fn untrusted_output_and_allocation_budgets_are_enforced() {
    let mut vm = bytecode::Vm::new();
    vm.set_policy(
        RuntimePolicy::untrusted(sandbox()).with_budgets(ResourceBudgets {
            max_steps: 1_000_000,
            max_output_bytes: 8,
            max_allocation: 16,
            max_wall_time: None,
        }),
    );
    vm.load_program(compile_source("public fn main(): void { println(\"hello world\"); }"));
    let err = vm.run().expect_err("output budget must stop the program");
    assert!(err.contains("output budget"), "unexpected error: {}", err);

    assert!(
        natives::checked_len(32, "test").is_err(),
        "allocation budget must be applied to native reads"
    );
    assert!(natives::checked_len(8, "test").is_ok());
}

fn run_untrusted(src: &str) -> Result<(), String> {
    let mut vm = bytecode::Vm::new();
    vm.set_policy(RuntimePolicy::untrusted(sandbox()));
    vm.load_program(compile_source(src));
    vm.run()
}

#[test]
fn untrusted_compiled_subprocess_native_fails_fatally() {
    let err = run_untrusted("public fn main(): void { Subprocess_runFull(\"echo\"); }")
        .expect_err("subprocess native must be denied");
    assert!(err.contains("Subprocess_runFull"), "unexpected error: {}", err);
    assert!(err.contains("denied"), "unexpected error: {}", err);
}

#[test]
fn untrusted_compiled_network_natives_fail_fatally() {
    for (call, native) in [
        ("Net_connect(\"example.com\", 80)", "Net_connect"),
        ("Http_get(\"http://example.com\")", "Http_get"),
    ] {
        let src = format!("public fn main(): void {{ {}; }}", call);
        let err = run_untrusted(&src).expect_err("network native must be denied");
        assert!(err.contains(native), "unexpected error: {}", err);
        assert!(err.contains("denied"), "unexpected error: {}", err);
    }
}

#[test]
fn untrusted_compiled_ffi_native_fails_fatally() {
    let err = run_untrusted("public fn main(): void { Ctypes_dlopen(\"libc.so.6\"); }")
        .expect_err("FFI native must be denied");
    assert!(err.contains("Ctypes_dlopen"), "unexpected error: {}", err);
    assert!(err.contains("denied"), "unexpected error: {}", err);
}

#[test]
fn untrusted_compiled_denials_cover_all_dangerous_families() {
    // A bare `Class_method(...)` call is lowered to STATIC_CALL("Class", "method");
    // the gate checks the reconstructed `Class_method` name.
    for &native in DANGEROUS_NATIVES {
        let src = format!("public fn main(): void {{ {}(\"x\"); }}", native);
        let err = run_untrusted(&src)
            .expect_err("dangerous native must be denied when reached from compiled code");
        assert!(err.contains(native), "unexpected error for {}: {}", native, err);
        assert!(err.contains("denied"), "unexpected error for {}: {}", native, err);
    }
}

#[test]
fn untrusted_denies_native_reachable_only_through_builtin_fallback() {
    // Subprocess_runFull is in the builtin lookup table, but a fresh VM does
    // not register it. A compiled call can reach it only through the
    // lookup_builtin_native fallback in exec_static_call.
    assert!(natives::lookup_builtin_native("Subprocess_runFull").is_some());
    let mut trusted = bytecode::Vm::new();
    let err = trusted
        .call_native_by_name("Subprocess_runFull", &[])
        .expect_err("fallback native must not be pre-registered");
    assert!(
        err.contains("Unknown native function"),
        "unexpected error: {}",
        err
    );

    let err = run_untrusted("public fn main(): void { Subprocess_runFull(\"echo\"); }")
        .expect_err("fallback native must be denied");
    assert!(err.contains("Subprocess_runFull"), "unexpected error: {}", err);
    assert!(err.contains("denied"), "unexpected error: {}", err);
    assert!(
        !err.contains("Unknown static call"),
        "gate must deny before the fallback lookup: {}",
        err
    );
}

#[test]
fn untrusted_compiled_file_read_is_confined_to_sandbox_root() {
    let root = std::env::temp_dir().join(format!("titrate_sandbox_{}", std::process::id()));
    let shadow = root.join("etc").join("passwd");
    std::fs::create_dir_all(shadow.parent().expect("sandbox parent")).expect("create sandbox dir");
    std::fs::write(&shadow, "SANDBOX_SENTINEL").expect("write sandbox file");

    let src = "public fn main(): void { println(File_readFile(\"/etc/passwd\")); }";
    let mut vm = bytecode::Vm::new();
    vm.set_policy(RuntimePolicy::untrusted(root.clone()));
    vm.load_program(compile_source(src));
    vm.run().expect("confined file read must not be fatal");
    assert_eq!(vm.output, vec!["SANDBOX_SENTINEL".to_string()]);

    std::fs::remove_dir_all(&root).expect("remove sandbox dir");
}

/// Create a directory link without requiring privileges: a junction on
/// Windows, a symlink on Unix.
#[cfg(any(windows, unix))]
fn make_dir_link(link: &std::path::Path, target: &std::path::Path) {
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

#[cfg(any(windows, unix))]
fn remove_dir_link(link: &std::path::Path) {
    #[cfg(windows)]
    {
        // rmdir on a junction removes the link, never the target.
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

/// A link inside the sandbox must not redirect reads or writes outside it,
/// for the native dispatch, the inline File.* statics, or the second argument
/// of copy/rename.
#[cfg(any(windows, unix))]
#[test]
fn untrusted_file_access_cannot_follow_links_out_of_the_sandbox() {
    let base = std::env::temp_dir().join(format!("titrate_link_test_{}", std::process::id()));
    let root = base.join("sandbox");
    let outside = base.join("outside");
    std::fs::create_dir_all(&root).expect("root");
    std::fs::create_dir_all(&outside).expect("outside");
    std::fs::write(outside.join("secret.txt"), "OUTSIDE_SECRET").expect("secret");
    std::fs::write(root.join("inside.txt"), "INSIDE").expect("inside");
    make_dir_link(&root.join("link"), &outside);

    let run = |src: &str| -> Result<(), String> {
        let mut vm = bytecode::Vm::new();
        vm.set_policy(RuntimePolicy::untrusted(root.clone()));
        vm.set_working_dir(root.clone());
        vm.load_program(compile_source(src));
        vm.run()
    };

    let err = run("public fn main(): void { println(File_readFile(\"link/secret.txt\")); }")
        .expect_err("read through a link must be denied");
    assert!(
        err.contains("E5001") || err.contains("outside sandbox"),
        "unexpected error: {}",
        err
    );
    assert!(!err.contains("OUTSIDE_SECRET"));

    let err = run("public fn main(): void { println(File.readFile(\"link/secret.txt\")); }")
        .expect_err("inline read through a link must be denied");
    assert!(
        err.contains("E5001") || err.contains("outside sandbox"),
        "unexpected error: {}",
        err
    );

    let _ = run("public fn main(): void { File_writeFile(\"link/pwned.txt\", \"x\"); }");
    assert!(
        !outside.join("pwned.txt").exists(),
        "write escaped through a link"
    );

    let _ = run(
        "public fn main(): void { File_copy(\"inside.txt\", \"link/exfil.txt\"); }",
    );
    assert!(
        !outside.join("exfil.txt").exists(),
        "copy destination escaped through a link"
    );

    remove_dir_link(&root.join("link"));
    std::fs::remove_dir_all(&base).expect("remove test dirs");
}

#[test]
fn untrusted_heap_budget_stops_string_doubling() {
    let mut vm = bytecode::Vm::new();
    vm.set_policy(RuntimePolicy::untrusted(sandbox()).with_budgets(ResourceBudgets {
        max_steps: 1_000_000,
        max_output_bytes: 8 * 1024 * 1024,
        max_allocation: 1 << 20,
        max_wall_time: None,
    }));
    vm.load_program(compile_source(
        "public fn main(): void { let s = \"x\"; while (true) { s = s + s; } }",
    ));
    let err = vm.run().expect_err("heap budget must stop the doubling loop");
    assert!(err.contains("heap budget"), "unexpected error: {}", err);
    assert!(
        !err.contains("step limit"),
        "heap cap must trip before the step cap: {}",
        err
    );
}

#[test]
fn trusted_vm_has_no_heap_budget() {
    let mut vm = bytecode::Vm::new();
    vm.set_policy(RuntimePolicy::trusted());
    vm.load_program(compile_source(
        "public fn main(): void { let s = \"x\"; let i = 0; while (i < 20) { s = s + s; i = i + 1; } println(s); }",
    ));
    vm.run().expect("trusted run must not be capped");
    assert_eq!(vm.output.len(), 1);
    assert_eq!(vm.output[0].len(), 1 << 20);
}

#[test]
fn untrusted_small_program_runs_under_heap_budget() {
    let mut vm = bytecode::Vm::new();
    vm.set_policy(RuntimePolicy::untrusted(sandbox()));
    vm.load_program(compile_source(
        "import tt::util::ArrayList;\n\
         public fn main(): void {\n\
             let list: ArrayList<string> = new ArrayList<string>();\n\
             list.add(\"a\");\n\
             list.add(\"b\");\n\
             let s = \"hello\" + \" \" + \"world\";\n\
             println(s);\n\
         }",
    ));
    vm.run().expect("small program must run under the heap budget");
    assert_eq!(vm.output, vec!["hello world".to_string()]);
}

#[test]
fn trusted_mode_compiles_and_loads_denied_native_sources() {
    let sources = [
        "public fn main(): void { Subprocess_runFull(\"echo\"); }",
        "public fn main(): void { Net_connect(\"example.com\", 80); }",
        "public fn main(): void { Http_get(\"http://example.com\"); }",
        "public fn main(): void { Ctypes_dlopen(\"libc.so.6\"); }",
    ];
    for src in sources {
        let compiled = compile_source(src);
        let mut vm = bytecode::Vm::new();
        vm.set_policy(RuntimePolicy::trusted());
        vm.load_program(compiled);
    }
}

