# persistentqueue

The `tt.datastruct.PersistentQueue` module provides `PersistentQueue<E>`, an immutable FIFO queue where each enqueue or dequeue returns a new version and leaves the earlier one intact.

```titrate
import tt::datastruct::PersistentQueue;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty persistent queue. |
| `enqueue(value: E): PersistentQueue<E>` | Return a version with `value` at the back. |
| `dequeue(): PersistentQueue<E>` | Return a version without the front element; returns `this` if empty. |
| `peek(): E` | Front element, or `null` if empty. |
| `size(): int` | Number of elements. |
| `isEmpty(): bool` | True when there are no elements. |

## Example

```titrate
let empty: PersistentQueue<int> = new PersistentQueue<int>();
let one: PersistentQueue<int> = empty.enqueue(1);
let many: PersistentQueue<int> = one.enqueue(2).enqueue(3);

io::println(Integer.toString(many.peek()));  // 1

let tail: PersistentQueue<int> = many.dequeue();
io::println(Integer.toString(tail.peek()));  // 2
io::println(Integer.toString(many.size()));  // 3, old version intact
```

## Notes

- Versions are kept by copying the backing list, so each operation is O(n).
- `peek()` returns `null` on an empty queue; `dequeue()` on an empty queue returns the same queue.
