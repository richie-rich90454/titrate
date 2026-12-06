# refcount

`tt.util.RefCount<T>` is a shared cell carrying an explicit strong reference count. Titrate is garbage-collected, so the cell never frees memory; it models retain/release bookkeeping for ownership-aware code and interop shims.

```titrate
import tt.util.RefCount;
```

## API

| Signature | Description |
|-----------|-------------|
| `new RefCount<T>(value: T)` | Wrap `value` with an initial count of 1. |
| `get(): T` | Return the wrapped value. |
| `set(value: T): T` | Replace the value; returns the previous one. |
| `retain(): int` | Increment the count; returns the new count. |
| `release(): int` | Decrement (never below zero); returns the new count. |
| `count(): int` | Current count. |
| `isUnique(): bool` | Count is exactly 1. |
| `isShared(): bool` | Count is greater than 1. |
| `isReleased(): bool` | Count is 0. |
| `toString(): string` | `RefCount(<value>, <count>)`. |

Module-level:

| Signature | Description |
|-----------|-------------|
| `refCount<T>(value: T): RefCount<T>` | Create a cell with an initial count of one. |

## Example

```titrate
import tt.util.RefCount;

let cell = refCount<string>("x");
cell.retain();                 // count 2, shared
cell.release();               // count 1, unique
cell.release();               // count 0, released
io::println(Integer.toString(cell.count())); // 0
```

## Notes

- `release` floors at zero; extra releases do not go negative.
- The count is bookkeeping only; no memory is reclaimed.
