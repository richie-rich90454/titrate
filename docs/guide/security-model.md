# Security model

This document describes the trust model that actually exists in the source
today. It is not a threat model for a hardened sandbox: the project documents
untrusted mode as a best-effort barrier (`HANDOFF.md` section 4).

Sources: `trc/src/runtime_policy.rs`, `trc/src/security/*.rs`,
`lib/tt/security/*.tr`, `lib/tt/secrets/SecretToken.tr`,
`lib/tt/datastruct/Capability*.tr`, `trc/src/bytecode/vm/*` and
`HANDOFF.md` section 4.

## 1. Where the policy is fixed

`RuntimePolicy` is held per VM (`trc/src/bytecode/vm/mod.rs`). A VM starts with
`RuntimePolicy::trusted()`; `Vm::set_policy` replaces it. `trc/src/main.rs`
installs `RuntimePolicy::untrusted(sandbox)` only when the `--untrusted` flag is
present, with `sandbox` set to the source file's canonical parent directory
(`root_dir`). An untrusted program is therefore confined to the tree the script
lives in, not the process working directory. `--untrusted` is rejected together
with `--native` or `--emit-ir`: it is a bytecode-VM-only mode, and `--jit` falls
back to the VM under it (`trc/src/main.rs`).

`RuntimePolicy` has four private fields (`trc/src/runtime_policy.rs`):

| Field | Type | Trusted value | Untrusted value |
|---|---|---|---|
| `trusted` | `bool` | `true` | `false` |
| `budgets` | `ResourceBudgets` | `u64::MAX`, `usize::MAX`, `usize::MAX`, no wall-clock limit | 1,000,000 steps; 8 MiB output; 64 MiB allocation; 60 s wall clock |
| `sandbox_root` | `Option<PathBuf>` | `None` | `Some(root)` from `untrusted(root)` |
| `max_call_depth` | `usize` | `DEFAULT_MAX_CALL_DEPTH` (10,000) | `UNTRUSTED_MAX_CALL_DEPTH` (1,000) |

The untrusted constants are `UNTRUSTED_MAX_STEPS = 1_000_000`,
`UNTRUSTED_MAX_OUTPUT_BYTES = 8 * 1024 * 1024`,
`UNTRUSTED_MAX_ALLOCATION = 64 * 1024 * 1024` and
`UNTRUSTED_MAX_CALL_DEPTH = 1_000`. `with_budgets` and `with_max_call_depth`
can replace them; the comment on `with_budgets` says it is for tightening, but
nothing in the type enforces that.

`max_call_depth` sits on `RuntimePolicy` rather than on `ResourceBudgets`
because `ResourceBudgets` is built with field-exhaustive struct literals
elsewhere (`trc/src/bytecode/vm/mod.rs`), which a new field would break.
`Vm::set_policy` copies it into the VM's frame limit (section 6).


`ResourceBudgets` is converted to the security module's `ResourceBudget` in
`RuntimePolicy::security_policy`. The security module has its own
`ResourceBudget::UNLIMITED` and `RESTRICTED` constants with the same values
(`trc/src/security/policy.rs`).

## 2. Trusted versus untrusted

**Trusted (default).** Every gate is a pass-through. `enforce_native` returns
`Ok(())` immediately, `enforce_path` returns the requested path unchanged, and
the budgets are effectively unlimited (`trc/src/runtime_policy.rs`). This is
the VM's historical behavior.

**Untrusted (`--untrusted`).** A native call must pass two gates
(`RuntimePolicy::enforce_native`):

1. The `SecurityEnforcer` capability check against `SecurityPolicy::untrusted`.
2. The historical allowlist in `RuntimePolicy::is_allowlisted`.

The allowlist accepts these name families:

`io_`, `Math_`, `MathAdvanced_`, `MathTrig_`, `String_`, `Integer_`, `Long_`,
`Double_`, `Boolean_`, `Char_`, `ArrayList_`, `HashMap_`, `HashSet_`,
`Iterator_`, `Array_`, `Json_`, `JsonValue_`, `Base64_`, `Hex_`, `Url_`,
`Hash_`, `Hasher_`, `Regex_`, `Random_`, `File_`, `Path_`, `Dir_`, `Time_`,
`Gc_`, `TypeName_`

plus the exact names `println`, `print`, `toString`, `parseInt`, `Ok`, `Err`,
`IO_readLine`, `IO_readAll`.

The comment in `runtime_policy.rs` explains the allowlist exists so newly added
natives cannot become callable by accident.

## 3. Capabilities

`Capability` has 16 variants (`trc/src/security/capability.rs`): `Pure`, `Io`,
`FileSystemRead`, `FileSystemWrite`, `Process`, `Network`, `Ffi`, `Signals`,
`Registry`, `SystemControl`, `Threading`, `Database`, `Graphics`, `Audio`,
`Environment`, `ResourceBudget`.

The untrusted default set, `CapabilitySet::safe_default()`, grants exactly:

- `Pure`
- `Io`
- `FileSystemRead`
- `FileSystemWrite`

Everything else is withheld. `Capability::is_dangerous()` is defined as
"not one of those four", so the withheld set is `Process`, `Network`, `Ffi`,
`Signals`, `Registry`, `SystemControl`, `Threading`, `Database`, `Graphics`,
`Audio`, `Environment`, `ResourceBudget`.

Filesystem access is granted because paths are supposed to be confined by the
path gate. `ResourceBudget` is withheld from the default set, but budget
enforcement is separate from the native capability gate (section 6).

Native names are classified by family (`CLASSIFICATION_RULES` and
`classify_filesystem` in `capability.rs`):

| Prefixes / names | Capability |
|---|---|
| `Ctypes_`, `Struct_`, `Mmap_` | `Ffi` |
| `Subprocess_`, `Process_`, `Multiprocessing_` | `Process` |
| `Sys_exit`, `Os_`, `Platform_` | `SystemControl` |
| `Signal_` | `Signals` |
| `WinReg_` | `Registry` |
| `Net_`, `Http_`, `Socket_`, `UdpSocket_`, `Udp_`, `Tcp_`, `Dns_`, `Ssl_`, `Ftp_`, `Ws_`, `WebSocket_` | `Network` |
| `File_` with `write*`, `append`, `create*`, `delete`, `copy`, `rename`, `move`, `remove`, `truncate`, `chmod`, `set*`, `open`, `seek`, `flush`, `tryLock`, `unlock`; `Dir_` with `create`, `mkdir`, `remove*`, `copy`, `move`; `Path_` with `remove`, `set*`; `TempFile_` | `FileSystemWrite` |
| other `File_`, `Dir_`, `Path_` | `FileSystemRead` |
| `Sqlite_` | `Database` |
| `Graphics_`, `Window_`, `Render_` | `Graphics` |
| `Audio_`, `Sound_` | `Audio` |
| `Thread_` | `Threading` |
| `Env_`, `Environment_` | `Environment` |
| `io_`, `IO_` | `Io` |
| `Math_`, `MathAdvanced_`, `MathTrig_`, `String_`, `Integer_`, `Long_`, `Double_`, `Boolean_`, `Char_`, `ArrayList_`, `HashMap_`, `HashSet_`, `Iterator_`, `Array_`, `Json_`, `JsonValue_`, `Base64_`, `Hex_`, `Url_`, `Hash_`, `Hasher_`, `Regex_`, `Random_`, `Time_`, `Gc_`, `TypeName_`; exact `println`, `print`, `toString`, `parseInt`, `Ok`, `Err` | `Pure` |

Anything unmatched is classified as `Ffi`, which the untrusted policy does not
grant, so an unknown native is denied. This is the safe default: a host can
bind any native, so an unregistered name must be assumed to reach arbitrary
host code. A host adding a benign native registers it explicitly with
`CapabilityRegistry::register`. The runtime allowlist (section 2) remains a
second gate on top of the capability check.


## 4. Path confinement

There are two different path paths in the source, and they behave differently.

**Relative `File_`/`Dir_`/`Path_` first arguments.** `Vm::invoke_native` checks
only when the policy is untrusted, the native name starts with one of those
prefixes, and the first argument is a string. Absolute paths are skipped
(`trc/src/bytecode/vm/mod.rs`). For a relative path it calls
`RuntimePolicy::enforce_path`, which builds a `SecurityEnforcer` and calls
`SecurityEnforcer::enforce_path` (`trc/src/runtime_policy.rs`,
`trc/src/security/policy.rs`). That calls `confine_path` in
`trc/src/security/path.rs`:

- absolute prefixes, root components and `.` are dropped;
- `..` is folded lexically, and a `..` that would pop past the first segment is
  rejected as `ParentTraversal`;
- the result is joined to the root and canonicalized; for a not-yet-existing
  leaf, the nearest existing ancestor is canonicalized and the missing suffix
  appended;
- the canonical result must start with the canonical root, otherwise
  `OutsideRoot` is returned.

Because existing ancestors are canonicalized, symlinks are resolved at this
gate. The symlink-escape test in `trc/src/security/tests.rs` is
`#[cfg(unix)]`, so it does not run on Windows.

**Absolute paths, `File` object methods, and native path resolution.** These use
`confine_to_root` in `trc/src/bytecode/vm/natives/mod.rs` (directly, or through
`resolve_path`/`resolve_path_ctx`). `confine_to_root` normalizes components
lexically with `normalize_path`: it keeps prefix/root, drops `.`, pops on `..`,
and keeps normal components. If the normalized path is not under the root, it
rebuilds the path from the root using only normal components. It does not call
`canonicalize`, so it does not resolve symlinks.

The lexical limit is therefore real: re-rooting and `..` folding cannot see a
symlink that points outside the root, and there is a time-of-check /
time-of-use window between the confinement check and the actual open. This is
what `HANDOFF.md` section 4 means by "Confinement is lexical, so symlink escapes
are not blocked". The canonicalizing gate in `path.rs` is narrower in scope:
relative first-argument paths only.

**Lock sidecars.** `File_tryLock`/`File_unlock` operate on a sidecar file named
`<resolved>.lock`. When the VM has a sandbox root, `natives/file.rs` confines
that sidecar with `confine_resolved` before creating or removing it and returns
an E5001 denial when it escapes. Locking the sandbox root itself therefore
fails instead of writing `<sandbox>.lock` next to the sandbox.

## 5. Audit log and E5001 diagnostics

**Audit log** (`trc/src/security/audit.rs`): `AuditLog` is an in-memory,
append-only `Vec<AuditEvent>` with a monotonically increasing `sequence`
(wrapping). Each event carries the decision (`Allowed`/`Denied`), the
`NativeCallSite`, the `Capability`, and a detail string. Helpers include
`allowed_count`, `denied_count`, `events`, `to_json_array`, and per-event
`to_json` with fixed key order `sequence, decision, capability, call_site,
detail`.

One `AuditLog` lives inside each `SecurityEnforcer`. Note that
`RuntimePolicy::enforce_native` constructs a new `SecurityEnforcer` for each
call and discards it, so the VM's normal untrusted path does not retain or emit
this audit trail. The log is observable only where a caller keeps the enforcer
(for example the tests in `trc/src/security/tests.rs`).

**E5001** (`trc/src/security/diagnostic.rs`): `SECURITY_DENIAL_CODE` is the
string `"E5001"`, reserved for security-policy denials because the compiler
catalog occupies E0xxx-E3xxx. `CapabilityDenied` carries `code`, `capability`,
a boxed `NativeCallSite`, and `reason`. Its JSON form has fixed key order
`code, capability, call_site, reason`, and its display form is:

```
error[E5001]: capability '<CAP>' denied at native call site '<SITE>': <reason>
```

`NativeCallSite` always has a native name and optionally a module, function,
and 1-based `(line, column)`.

## 6. Resource budgets

The three budgets are applied in different places:

- **Steps.** `Vm::set_policy` sets `max_steps` to the policy value for
  untrusted runs (`max(1)`), and the VM checks `step_count > max_steps` in
  `step.rs`. In trusted mode an environment-derived limit can lower it.
- **Output.** `Vm::push_output` compares the sum of captured line lengths plus
  the new line against `max_output_bytes` and turns an overrun into a fatal
  error (`trc/src/bytecode/vm/mod.rs`). Newline separators are not counted.
- **Allocation and heap.** `Vm::set_policy` publishes
  `min(max_allocation, MAX_IO_BYTES)` through the natives' allocation budget
  (`MAX_IO_BYTES` is 512 MiB) and stores `max_allocation` as the VM's
  `heap_budget` for untrusted runs, charged incrementally by
  `charge_allocation` at the VM's allocation sites. `charge_frame` charges the
  argument values and local slots of every frame pushed by `call_function`,
  `call_closure_from_stack` and `call_closure_with_args`, so recursive
  functions are bounded by the same budget as the heap; `String_pad*` results
  are charged as well. Tail calls reuse their frame and are not re-charged, and
  frames pushed by method/constructor/static paths outside `call.rs` are not
  charged. Natives that consult the budget, such as the LZMA native via
  `ctx.allocation_budget`, honor it.
  `SecurityEnforcer` also has `enforce_allocation`, `enforce_steps` and
  `enforce_output`, but the VM does not call them; they are exercised by the
  security tests.
- **Wall clock.** `Vm::set_policy` turns `max_wall_time` into a deadline
  (`Instant::now() + duration`) and shares it with natives. The VM checks it
  each step (`step.rs`), and blocking natives can consult
  `natives::set_wall_deadline`. Untrusted runs get 60 seconds; trusted runs have
  no deadline by default.
- **Call depth.** `RuntimePolicy::max_call_depth` carries the limit (10,000
  trusted, 1,000 untrusted), and `Vm::set_policy` copies it into the VM. The
  frame stack in `call.rs` checks `frames.len() >= max_call_depth`.


## 7. Pure-.tr security helpers

These are ordinary standard-library Titrate classes. They are not wired into
the VM's Rust capability policy and add no runtime enforcement.

- **`Secret`** (`lib/tt/security/Secret.tr`): wraps a private string. The only
  raw access is `reveal()`; there is deliberately no `toString`, JSON or FFI
  conversion. `isEmpty()` and `equals()` are provided; `equals` walks every
  position and folds differences into one integer instead of short-circuiting.
  `riskComment()` records the exposure rule.
- **`SecretToken`** (`lib/tt/secrets/SecretToken.tr`): wraps a private value
  and exposes only `length()`, `isEmpty()`, `redactedPrefix(n)` and a redacted
  `toString()`. There is no `reveal()`. `redactedPrefix` returns `"***"` when
  `n <= 0` or `n >= length`, otherwise `n` leading characters plus `"***"`.
- **`PermissionSet`** (`lib/tt/security/PermissionSet.tr`): string permission
  bits with `allow`/`deny` lists. Deny wins over allow, `"*"` is a wildcard for
  both lists, `implies` is an alias for `isAllowed`, and the bit lists are
  returned as clones.
- **`PolicyRule`** (`lib/tt/security/PolicyRule.tr`): one
  subject/action/resource/effect rule. Fields match exactly unless the pattern
  is `"*"`. `evaluate` is default-deny: it returns `"allow"` only when the rule
  matches and the effect is `"allow"`.
- **`AccessLog`** (`lib/tt/security/AccessLog.tr`): append-only list of
  `(subject, action, resource, decision)` tuples. API: `record`, `size`,
  `isEmpty`, `snapshot`, `filterBySubject`, `countByDecision`, `summary`.
  There is no remove or clear.
- **`CapabilitySet<E>`** (`lib/tt/datastruct/CapabilitySet.tr`): maps a value to
  one capability string; `contains(value, required)` is an exact comparison.
- **`CapabilityMap<K, V>`**: stores values with a per-key capability;
  `get(key, required)` returns `null` on a missing key or wrong capability.
- **`CapabilityList<E>`**: indexed values with parallel capability strings;
  `get(index, required)` returns `null` on a bad index or wrong capability.
- **`CapabilityDeque<E>`**: front and back operations gated by separate token
  strings; wrong tokens return `false` or `null`.
- **`CapabilityCollection<V>`**: elements carry required capabilities; a caller
  may present the collection's master capability or an element's capability.
  Denial throws `"CapabilityDenied: ..."` rather than returning no access.
  `filterByCapability` returns only elements the caller may access.

These types use string tokens and ordinary object fields. They are access
conveniences, not cryptographic capabilities.

## 8. What is not yet enforced

The following are limitations visible in the sources, not claims of a hardened
sandbox:

- **No external security review.** `HANDOFF.md` section 4 states that none has
  been done and says to treat untrusted mode as a best-effort barrier.
- **VM heap growth is bounded per allocation site.** Untrusted runs carry a
  `heap_budget` equal to `max_allocation` (64 MiB by default), charged by
  `charge_allocation` at the VM's allocation sites, including the argument and
  local slots of frames pushed through `call.rs`. Tail-call frames are reused
  rather than charged, and frames pushed by method, constructor and static
  call paths outside `call.rs` are not charged yet. Allocations outside the
  charged sites, or inside natives that ignore the allocation budget, are not
  covered. The VM has no tracing GC by design (ownership/regions are the memory
  model, and `Gc.collect()` is a hint).
- **Path confinement is check-only (TOCTOU).** The gate canonicalizes and
  checks containment, then the native opens the path later. A program that can
  create or rename entries inside the sandbox can swap a checked path for a
  link between check and use; the check and the open are not one atomic
  operation. Closing this needs directory-handle-relative opens
  (`openat`/`O_NOFOLLOW` on Unix, `CreateFile` with reparse-point avoidance on
  Windows), not another canonicalize.
- **Path confinement is partly lexical.** Absolute-path re-rooting, `File`
  object methods and native resolution through `confine_to_root` normalize
  components without resolving symlinks. The canonicalizing `confine_path`
  gate applies only to relative first arguments of `File_`/`Dir_/`/`Path_`
  natives; the symlink-escape test is Unix-only. Only the first argument is
  inspected by the VM-level gate (copy/rename/move also check the second).
- **No compile-time confinement.** Capability checks happen at native dispatch
  in the VM. There is no static analysis that rejects an untrusted program's
  forbidden native calls before execution, so a denial surfaces as a runtime
  E5001 error (fatal for the program) rather than a compile error.
- **The audit log is not retained on the VM path.** `RuntimePolicy` creates and
  drops a `SecurityEnforcer` per call, so audit events from normal untrusted
  execution are not persisted or exported. There is no file sink, rotation, or
  retention policy in the source.
- **Unknown native names are denied as `Ffi`.** Classification is
  family-based; a host-added native is denied in untrusted mode unless the
  host registers a capability with `CapabilityRegistry::register`.

- **Untrusted mode is limited to the bytecode VM.** `--untrusted` is rejected
  with `--native` and `--emit-ir` (`trc/src/main.rs`).
- **The pure-.tr helpers are not enforcement.** `Secret` stores an ordinary
  string and `reveal()` returns it; its `equals` is described as
  "constant-time-style", not a cryptographic guarantee. `SecretToken`
  intentionally reveals `n` leading characters through `redactedPrefix`.
  `PermissionSet`, `PolicyRule`, `AccessLog` and the `Capability*` collection
  types use caller-supplied string tokens, and the collection comments state
  that they guard the container rather than every member. None of them is
  connected to `RuntimePolicy`.
