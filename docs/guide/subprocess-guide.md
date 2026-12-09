# Subprocesses with Popen

`tt::lang::Subprocess` wraps process control in two classes: `Popen` for a live child you can inspect and signal, and `SubprocessResult` for captured output. The implementation in `lib/tt/lang/Subprocess.tr` is handle-based: the child is owned by a native registry and addressed by an opaque `long` handle, not by its process id.

## The handle is the authority

`Popen` exposes `command`, `args`, `pid`, `stdout`, `stderr`, `exitCode`, and `running`, plus a private `long handle`. The constructor joins `command` and each argument with spaces, spawns the child through the platform shell, and stores the returned handle:

```titrate
this.handle = Subprocess_popenSpawn(fullCmd);
this.pid = Subprocess_popenPid(this.handle);
this.running = this.handle > 0;
```

The source comment is explicit about the split: `pid` is only a reportable id, never a signal target. On the native side (`trc/src/bytecode/vm/natives/subprocess.rs`), `Subprocess_popenSpawn` keeps the live `Child` in a registry keyed by a monotonically increasing handle and returns that handle. Because every later operation looks the handle up in the registry, a recycled pid or pid 0 can never be reached by accident.

One detail: the constructor concatenates the command and arguments with spaces and hands the string to the shell (`cmd /C` on Windows, `sh -c` elsewhere). Arguments that need quoting must be quoted by the caller.

## Starting and waiting

```titrate
import tt::lang::Subprocess;
import tt::util::ArrayList;
import tt::util::Pair;

let args: ArrayList<string> = new ArrayList<string>();
args.add("-c");
args.add("sleep 10");
let child: Popen = new Popen("sh", args);

let pid: int = child.getPid();     // reportable only
let alive: bool = child.isRunning();
let code: int = child.wait(2000);  // -1 on timeout, child killed
```

`wait(timeoutMs)` calls `Subprocess_popenWait`, which removes the handle from the registry and reaps the child. A negative timeout waits forever. On timeout the native kills and reaps the child, then returns `-1`; an unknown handle also returns `-1`. `wait` sets `running` to false and stores the result in `exitCode`.

`isRunning()` consults `Subprocess_popenRunning`, which calls `try_wait` on the registered child and returns false once it has exited.

## Signalling a live handle only

```titrate
child.terminate();   // sendSignal(15), running = false, exitCode = -15
child.kill();        // sendSignal(9),  running = false, exitCode = -9
```

Both methods first check `running`, then go through `sendSignal(signal)`, which calls `Subprocess_popenSignal(this.handle, signal)`. The native side re-checks the registry:

- unknown handle: returns `-1`, nothing is signalled;
- child already exited (`try_wait` reports it): returns `-1`, nothing is signalled;
- otherwise on Unix it calls `libc::kill(child.id(), sig)` (signal `0` is an existence probe that delivers nothing);
- on non-Unix platforms it calls `child.kill()`, so the numeric signal is only meaningful on Unix.

The native returns `0` on success and `-1` on failure, but the `Popen` methods ignore that return value and update `running`/`exitCode` themselves.

## Captured output

`SubprocessResult` carries `stdout`, `stderr`, `returnCode`, and `pid`:

```titrate
public class SubprocessResult {
    public string stdout;
    public string stderr;
    public int returnCode;
    public int pid;
    // ...
}
```

`Popen.communicate(input, timeoutMs)` waits with the timeout and returns a `Pair<string, string>` of `(stdout, stderr)`:

```titrate
let result: Pair<string, string> = child.communicate("", 5000);
let out: string = result.first;
let err: string = result.second;
```

Two current limits are recorded in the source itself:

- `Popen` never assigns captured output to its `stdout`/`stderr` fields, so `communicate` currently returns those empty fields.
- The `input` argument is not delivered to an already-spawned child, because the spawn native pipes stdout/stderr only. The source marks this with a `shortcut:` comment to upgrade if stdin is exposed.

The module-level helpers `runFull`, `runWithInput`, and `runWithTimeout` currently return a neutral `SubprocessResult("", "", -1, 0)`. A `shortcut:` comment explains why: the native bridge has no return-type entry for the `Subprocess_*` natives, so a native build would decode their class result as an `i32` and fault on the first field read. The native implementations exist, but the stdlib wrappers stay neutral until the bridge declares `SubprocessResult`.

## Summary

| Operation | Goes through | Target |
|---|---|---|
| `getPid()` | cached `pid` field | report only |
| `isRunning()` | `Subprocess_popenRunning(handle)` | registry entry |
| `sendSignal(s)` / `terminate()` / `kill()` | `Subprocess_popenSignal(handle, s)` | live handle only |
| `wait(timeoutMs)` | `Subprocess_popenWait(handle, timeoutMs)` | registry entry, then reap |
