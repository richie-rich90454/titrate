# Subprocesses with Popen

Two modules provide process control:

- `tt::subprocess::Subprocess` (in `lib/tt/subprocess/Subprocess.tr`) is the
  high-level surface: `run`, `exec`, `checkOutput`, `checkCall`, and a `Popen`
  you can inspect, signal, feed, and read.
- `tt::lang::Subprocess` (in `lib/tt/lang/Subprocess.tr`) is a thinner `Popen`
  that captures output by shell redirection into temp files.

This guide covers `tt::subprocess::Subprocess`, whose `Popen` is backed by a
native handle registry.

## The handle is the authority

The native launcher (`trc/src/bytecode/vm/natives/subprocess.rs`) owns each live
child in a registry keyed by a monotonically increasing `long` handle.
`Popen.pid()` is only a reportable id; every signal, wait, and stdin write goes
through the handle, so a recycled pid or pid 0 can never be targeted.

Spawning is lazy. The constructor stores the command, `cwd`, and `env`; the child
starts on the first operation (`pid`, `pollOptional`, `wait`, `writeStdin`,
`readStdout`, ...). That lets you choose the stream modes first:

```titrate
import tt::subprocess::Subprocess;
import tt::util::HashMap;

let env: HashMap<string, string> = new HashMap<string, string>();
let p: Popen = new Popen("echo hi", "", env);
p.setStdoutMode(DEVNULL());
p.setStderrMode(PIPE());
let code: int = p.wait();
```

The command line always goes through the platform shell (`cmd /C` on Windows,
`sh -c` elsewhere), so builtins and shell syntax work. Quote arguments yourself.

## Selecting streams

`PIPE()`, `DEVNULL()`, and `INHERIT()` are the stream sentinels:

| Constant | Value | Meaning |
|---|---|---|
| `PIPE()` | `-1` | Capture the stream (default for stdin/stdout/stderr) |
| `DEVNULL()` | `-3` | Discard the stream |
| `INHERIT()` | `-4` | Pass the parent's stream through |

Use `setStdoutMode`, `setStderrMode`, and `setStdinMode` before the child starts.
Piped stdout/stderr are drained by reader threads, so a chatty child cannot block
on a full pipe, and are mirrored to temp files that the `PopenReader` objects
read while the child runs. `DEVNULL` and `INHERIT` produce no captured output.

## Working directory and environment

The constructor takes `cwd` and `env`:

```titrate
let env: HashMap<string, string> = new HashMap<string, string>();
env.put("GREETING", "hello");
let p: Popen = new Popen("echo $GREETING", "/tmp", env);
p.wait();
```

- A non-empty `cwd` becomes the child's working directory.
- `env` entries are merged into the inherited environment. CPython's `env`
  replaces the environment instead; an empty map here is a no-op.
- `TEMP` (or `/tmp`) is where captured-output files are written.

## Exit status

`wait()` returns the exit code as an `int`. `waitStatus(timeoutMs)` (and
`getStatus()` afterwards) returns an `ExitStatus` object following CPython's
`Popen.returncode` convention:

```titrate
let st: ExitStatus = p.waitStatus(-1);
if (st.isSignaled()) {
    io::println("killed by signal " + st.signal());
} else {
    io::println("exited with " + st.exitedCode());
}
```

| Helper | Meaning |
|---|---|
| `returncode` | CPython return code (`long`) |
| `isExited()` / `exited` | Normal exit, a code is available |
| `isSignaled()` / `signaled` | Killed by a signal (Unix) |
| `signal()` | Terminating signal, or 0 |
| `exitedCode()` | Normal exit code, or 0 when signaled |

Platform semantics:

- **Unix:** a normal exit reports its code; a signal death reports the negative
  signal (`SIGKILL` → `-9`, `SIGTERM` → `-15`).
- **Windows:** there are no signals, so the OS exit code is reported as an
  unsigned 32-bit value (`0xC000013A` → `3221225786`), matching CPython. A
  `TerminateProcess` (from `kill`) reports code `1`.

`kill()` and `terminate()` still set `returnCode` to `-9` and `-15` for
compatibility; the real platform status is available through `statusValue`.

A timeout kills the child and reports `-1`. An unknown handle also reports `-1`.

## stdin, output, and cleanup

```titrate
p.writeStdin("data\n");   // bytes written, or -1 when stdin is closed
p.closeStdin();
let map: HashMap<string, string> = p.communicate(); // waits, returns stdout/stderr
```

`communicateInput(input, timeoutMs)` writes input, closes stdin, waits, and
returns the same map. `readStdout()` / `readStdoutLine()` / `stdoutAvailable()`
(and the stderr equivalents) read captured output incrementally while the child
runs. `close()` waits for the child if needed and deletes the temp files.

## Module helpers

```titrate
let code: int = Subprocess.run("echo hi");        // exit code
let out: string = Subprocess.exec("echo hi");     // stdout
let result: SubprocessResult = Subprocess.runResult("echo hi");
Subprocess.checkCall("echo hi");                  // throws on non-zero
let text: string = Subprocess.checkOutput("echo hi");
let last: int = Subprocess.exitCode();
```

Shell syntax in command strings follows the platform shell (`cmd /C` or `sh -c`).

`SubprocessResult` carries `stdout`, `stderr`, and `returnCode`.

## Summary

| Operation | Goes through | Target |
|---|---|---|
| `pid()` | `Subprocess_popenPid(handle)` | report only |
| `pollOptional()` | `Subprocess_popenRunning(handle)` | registry entry |
| `kill()` / `terminate()` | `Subprocess_popenSignal(handle, s)` | live handle only |
| `writeStdin()` / `closeStdin()` | `Subprocess_popenSignal(handle, -1/-2)` | live handle stdin |
| `wait()` / `waitStatus()` | `Subprocess_popenWait(handle, timeout, [status])` | registry entry, then reap |
