# ArrayBlockingQueue

A bounded, array-backed FIFO queue. Blocking operations are emulated with
explicit waiter counters and `Result` errors instead of suspending OS threads,
so `put`/`take` report precisely when they would have blocked.

```titrate
import tt::datastruct::ArrayBlockingQueue;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init(capacity: int)` | Create a queue (throws if capacity < 1) |
| `offer` | `offer(element: E): Result<bool, string>` | Non-blocking insert; `Err("QueueFull")` when full |
| `put` | `put(element: E): Result<bool, string>` | Insert; `Err` when full and records a waiter |
| `poll` | `poll(): Result<E, string>` | Remove head; `Err("QueueEmpty")` when empty |
| `take` | `take(): Result<E, string>` | Remove head; `Err` when empty and records a waiter |
| `peek` | `peek(): Result<E, string>` | Inspect head without removing |
| `size` | `size(): int` | Current element count |
| `remainingCapacity` | `remainingCapacity(): int` | Free slots |
| `isFull` | `isFull(): bool` | Whether at capacity |
| `isEmpty` | `isEmpty(): bool` | Whether empty |
| `capacity` | `capacity(): int` | Configured capacity |
| `waitingTakerCount` | `waitingTakerCount(): int` | Recorded blocked takers |
| `waitingOffererCount` | `waitingOffererCount(): int` | Recorded blocked offerers |
| `clear` | `clear(): void` | Drop all elements and reset indices |

## Example

```titrate
import tt::datastruct::ArrayBlockingQueue;

let q = new ArrayBlockingQueue<int>(2);
q.offer(1);
q.offer(2);
io::println(Boolean.toString(q.isFull()));     // true
io::println(q.offer(3).unwrapErr());           // QueueFull

let first = q.poll();                         // Ok(1)
io::println(Integer.toString(first.unwrap()));
io::println(Integer.toString(q.remainingCapacity())); // 1
q.clear();
```

## Notes

- `offer` returns `Ok(true)` on success; a full queue is always an `Err`, never
  `Ok(false)`.
- `put` on a full queue increments `waitingOffererCount` and returns an error;
  a subsequent `poll`/`take` decrements it. The caller is never suspended.
- `take` on an empty queue increments `waitingTakerCount`; a subsequent
  `offer`/`put` decrements it.
- `poll`/`peek` return `Err("QueueEmpty")`; `take` returns
  `Err("QueueEmpty: blocking take cannot proceed")` and `put` returns
  `Err("QueueFull: blocking put cannot proceed")`.
- The constructor throws for `capacity < 1`.
