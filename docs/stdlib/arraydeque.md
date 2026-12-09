# ArrayDeque

An array-backed circular double-ended queue with wraparound growth. It starts
with capacity 8 and doubles when full, so it behaves as an unbounded deque.

```titrate
import tt::datastruct::ArrayDeque;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init()` | Create an empty deque (capacity 8) |
| `addFirst` | `addFirst(item: T): void` | Insert at the front |
| `addLast` | `addLast(item: T): void` | Append at the back |
| `removeFirst` | `removeFirst(): T` | Remove and return the front |
| `removeLast` | `removeLast(): T` | Remove and return the back |
| `peekFirst` | `peekFirst(): T` | Front element, or `null` if empty |
| `peekLast` | `peekLast(): T` | Back element, or `null` if empty |
| `size` | `size(): int` | Number of elements |
| `isEmpty` | `isEmpty(): bool` | Whether empty |
| `capacity` | `capacity(): int` | Current backing capacity |

## Example

```titrate
import tt::datastruct::ArrayDeque;

let d = new ArrayDeque<int>();
d.addLast(1);
d.addLast(2);
d.addFirst(0);                 // [0, 1, 2]

io::println(Integer.toString(d.peekFirst()));  // 0
io::println(Integer.toString(d.removeLast()));  // 2
io::println(Integer.toString(d.size()));        // 2
```

## Notes

- `removeFirst`/`removeLast` throw `"ArrayDequeError: remove from empty deque"`
  when empty; `peekFirst`/`peekLast` return `null` instead.
- The deque grows by doubling (`8`, `16`, ...) and never shrinks.
- Elements are stored in a circular buffer, so `addFirst` after removals reuses
  wrapped-around slots.
