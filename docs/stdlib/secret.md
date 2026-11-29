# secret

The `tt.security.Secret` module provides a `Secret` value type that refuses accidental exposure. It wraps a `string` in a private field and offers no implicit way to turn it into human-readable or serialized output.

```titrate
import tt::security::Secret;
```

## Why there is no display / JSON / FFI conversion

A plain `string` leaks easily: it is printed by debug output, embedded in log lines, serialized by JSON encoders, and converted by FFI boundaries without the author consciously deciding to expose it. `Secret` removes those paths deliberately:

- **No `toString()` / display_string.** There is no implicit or implicit-looking display method, so a `Secret` cannot end up in a log line, error message, or string concatenation by accident. Printing it is not supported.
- **No JSON conversion.** A serializer cannot walk into the private field and emit the raw value, so credentials cannot silently appear in an API response or dump.
- **No FFI conversion.** The value cannot be auto-marshalled across the native boundary, preventing it from copying into C buffers or native strings without an explicit decision.

To get the value out, a caller must call `reveal()` by name. That name is intentionally loud: it should stand out in review, grepping, and audit. `riskComment()` returns a one-line reminder of this rule, useful when someone is tempted to add a convenience conversion.

`equals()` is provided for authentication-style checks. It walks every position and folds the differences into a single `int` accumulator rather than short-circuiting on the first mismatch, so timing does not reveal how much of the value matched.

## Best effort, not a hardened enclave

This is a **language-level barrier against accidents, not a security boundary**. It helps prevent mistakes in ordinary code, but it does not protect against:

- code that calls `reveal()` deliberately,
- reflection, debuggers, memory dumps, or core files,
- other processes with access to the VM's address space,
- swapped or captured memory holding the underlying string,
- a compromised runtime or host.

`Secret` does not encrypt, zeroize, or isolate the value in protected memory. The backing `string` lives in the heap like any other. Treat it as a guardrail for developer behaviour, not as an enclave. For real secrets at rest or in transit, use dedicated secrets management, encryption, and OS-level protections.

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `(value: string)` | Wrap a value. |
| `reveal` | `(): string` | Explicitly return the raw value; the only exposure path. |
| `isEmpty` | `(): bool` | Whether the wrapped value has zero length. |
| `equals` | `(other: Secret): bool` | Constant-time-style comparison, no early exit. |
| `riskComment` | `(): string` | One-line note forbidding display/JSON/FFI conversion. |

## Example

```titrate
import tt::security::Secret;

public fn check(token: string, expected: Secret): bool {
    let supplied: Secret = new Secret(token);
    return supplied.equals(expected);
}
```

There is intentionally no way to print `expected` here. If a code path genuinely needs the raw value, it must call `expected.reveal()` explicitly.

## Tests

The module ships self-tests: `test_secret()` prints `PASS`/`FAIL`, and `run_all_secret_tests()` is the aggregator.
