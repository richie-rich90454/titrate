# BoundedQueue

A fixed-capacity FIFO ring buffer with explicit full/empty results. `offer` returns `Err("QueueFull")` when there is no space, and `poll`/`peek` return `Err("QueueEmpty")` when empty, so nothing is dropped silently.

```titrate
import tt::datastruct::BoundedQueue;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(capacity: int)` | Create; throws if capacity < 1. |
| `offer` | `offer(value: T): Result<bool, string>` | Enqueue, or `Err("QueueFull")`. |
| `poll` | `poll(): Result<T, string>` | Dequeue, or `Err("QueueEmpty")`. |
| `peek` | `peek(): Result<T, string>` | Inspect the head, or `Err("QueueEmpty")`. |
| `size` | `size(): int` | Current item count. |
| `capacity` | `capacity(): int` | Maximum size. |
| `isFull` | `isFull(): bool` | True when at capacity. |
| `isEmpty` | `isEmpty(): bool` | True when empty. |
| `clear` | `clear(): void` | Remove all items. |

## Example

```titrate
let q: BoundedQueue<int> = new BoundedQueue<int>(2);
q.offer(10);
q.offer(20);
io::println(Boolean.toString(q.offer(30).isErr())); // true: full

let first: Result<int, string> = q.poll(); // Ok(10)
io::println(Integer.toString(first.unwrap()));

q.offer(30); // now has room
io::println(Integer.toString(q.size())); // 2
```

## Notes

- Capacity must be at least 1; otherwise `init` throws.
- The buffer wraps around, so a long-lived queue reuses slots.
- `peek` does not remove the item.
