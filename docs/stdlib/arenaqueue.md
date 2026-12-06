# arenaqueue

The `tt.datastruct.ArenaQueue` module provides `ArenaQueue<E>`, a bounded FIFO queue whose buffered entries can be reclaimed at once with `reset`.

```titrate
import tt::datastruct::ArenaQueue;
```

## API

| Signature | Description |
|---|---|
| `fn init(capacity: int)` | Create an empty arena queue; throws if `capacity < 1`. |
| `offer(value: E): bool` | Append `value`; returns `false` when the queue is full. |
| `poll(): E` | Remove and return the front element, or `null` if empty. |
| `size(): int` | Number of buffered elements. |
| `reset(): void` | Drop all buffered elements. |

## Example

```titrate
let q: ArenaQueue<int> = new ArenaQueue<int>(3);
q.offer(10);
q.offer(20);
q.offer(30);

io::println(Boolean.toString(q.offer(40)));  // false, full
io::println(Integer.toString(q.poll()));     // 10
io::println(Integer.toString(q.size()));     // 2

q.reset();
io::println(Integer.toString(q.size()));     // 0
```

## Notes

- The queue is bounded by the capacity given at construction.
- Consumed entries are compacted once the head advances past the capacity, so backing storage stays bounded.
- `poll` returns `null` on an empty queue.
