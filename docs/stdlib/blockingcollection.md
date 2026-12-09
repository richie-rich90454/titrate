# BlockingCollection

A bounded FIFO collection with a one-way completion flag. `offer()` is a non-blocking add that reports refusal instead of dropping values, and `take()` is an explicit non-blocking remove. Once `completeAdding()` is called, no further values are accepted and `isCompleted()` becomes true after the queue drains.

```titrate
import tt::datastruct::BlockingCollection;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(capacity: int)` | Create with a maximum size; negatives clamp to 0. |
| `offer` | `offer(value: T): bool` | Add if not full and not completed. |
| `take` | `take(): T` | Remove and return the oldest item, or null if empty. |
| `peek` | `peek(): T` | Oldest item without removing, or null. |
| `completeAdding` | `completeAdding(): void` | Stop accepting new items. |
| `isAddingCompleted` | `isAddingCompleted(): bool` | Whether adding is closed. |
| `isCompleted` | `isCompleted(): bool` | Adding closed and queue empty. |
| `size` | `size(): int` | Current item count. |
| `capacity` | `capacity(): int` | Maximum size. |
| `isEmpty` | `isEmpty(): bool` | True when empty. |
| `isFull` | `isFull(): bool` | True when at capacity. |
| `clear` | `clear(): void` | Remove all items. |

## Example

```titrate
let q: BlockingCollection<int> = new BlockingCollection<int>(2);
q.offer(10);
q.offer(20);
io::println(Boolean.toString(q.offer(30))); // false: full

io::println(Integer.toString(q.take())); // 10
q.completeAdding();
q.take();
io::println(Boolean.toString(q.isCompleted())); // true
```

## Notes

- The "blocking" operations are a deterministic single-threaded emulation; there is no locking or thread suspension. Add locking before sharing across threads.
- `take()` and `peek()` return null rather than blocking or throwing.
- Zero capacity makes the queue permanently full.
