# ArenaDeque

A bounded double-ended queue backed by an arena-style list with one explicit
release point. Unlike a normal deque it never grows past its capacity; `reset`
releases the entire arena at once.

```titrate
import tt::datastruct::ArenaDeque;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init(capacity: int)` | Create a deque bounded by `capacity` (throws if < 1) |
| `addFront` | `addFront(value: E): bool` | Insert at the front; false if full |
| `addBack` | `addBack(value: E): bool` | Append at the back; false if full |
| `removeFront` | `removeFront(): E` | Remove and return the front, or `null` |
| `removeBack` | `removeBack(): E` | Remove and return the back, or `null` |
| `get` | `get(index: int): E` | Element at index, or `null` if out of range |
| `size` | `size(): int` | Number of stored elements |
| `reset` | `reset(): void` | Clear all elements and release the arena |

## Example

```titrate
import tt::datastruct::ArenaDeque;

let dq = new ArenaDeque<int>(3);
dq.addBack(1);
dq.addFront(0);
dq.addBack(2);
io::println(Boolean.toString(dq.addBack(3)));   // false: full

io::println(Integer.toString(dq.removeFront())); // 0
io::println(Integer.toString(dq.removeBack()));  // 2
dq.reset();                                     // empty again
```

## Notes

- Capacity is a hard bound: `addFront`/`addBack` return `false` when full and
  do not modify the deque.
- `removeFront`/`removeBack`/`get` return `null` for an empty deque or an
  out-of-range index rather than throwing.
- Duplicates are allowed; there is no key-based lookup.
- `reset` is the only bulk release; individual removals simply shrink the
  list. The constructor throws for `capacity < 1`.
