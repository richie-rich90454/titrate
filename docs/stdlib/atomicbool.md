# AtomicBool

An atomic boolean backed by a runtime handle.

```titrate
import tt::concurrent::AtomicBool;
```

## API

| Signature | Description |
|---|---|
| `AtomicBool.init(value: bool)` | Create with an initial value. |
| `get(): bool` | Current value. |
| `set(value: bool): void` | Store a value. |
| `compareAndSwap(expected: bool, newValue: bool): bool` | Set to `newValue` only if the current value equals `expected`; returns whether it swapped. |

## Example

```titrate
import tt::concurrent::AtomicBool;

let flag: AtomicBool = new AtomicBool(false);
flag.set(true);
io::println(Boolean.toString(flag.get()));                        // true
io::println(Boolean.toString(flag.compareAndSwap(true, false)));  // true
io::println(Boolean.toString(flag.get()));                        // false
```

## Notes

- Operations delegate to native `AtomicBool_*` functions through an integer handle.
- There is no blocking wait/notify; use other concurrency primitives for that.
- No destructor is exposed, so the handle lives for the process.
