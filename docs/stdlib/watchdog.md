# watchdog

The `tt.sys.Watchdog` class is a poll-based watchdog timer. The VM cannot run a background thread that executes closures, so callers drive it with `check()`/`poll()`; when the timer has not been kicked within the timeout, the callback fires once.

```titrate
import tt.sys.Watchdog;
```

## API

| Signature | Description |
|-----------|-------------|
| `new Watchdog(timeoutMs: long, onTimeout: fn(): void)` | Create an armed watchdog. |
| `kick(): void` | Rearm from now and clear any expiry. |
| `elapsed(): long` | Milliseconds since the last kick. |
| `remaining(): long` | Milliseconds left before expiry, clamped at zero. |
| `isExpired(): bool` | Whether the timeout has fired. |
| `getFireCount(): int` | Number of times the callback fired. |
| `getTimeout(): long` | Current timeout in milliseconds. |
| `setTimeout(timeoutMs: long): void` | Change the timeout. |
| `check(): bool` | Fire once if elapsed; returns the expired state. |
| `poll(): bool` | Alias for `check()`. |

Module-level:

| Signature | Description |
|-----------|-------------|
| `watchdog(timeoutMs: long, onTimeout: fn(): void): Watchdog` | Factory with the constructor's signature. |

## Example

```titrate
import tt.sys.Watchdog;

var fired = 0;
let w = watchdog(100L, fn(): void { fired = fired + 1; });
w.check();          // false while not expired
w.kick();           // rearm
if (w.check()) {
    io::println("timed out");
}
```

## Notes

- `check()` fires the callback at most once per arming; repeated calls keep returning `true` after expiry until `kick()`.
- `onTimeout` may be `null`, in which case the watchdog still expires and counts fires without invoking anything.
