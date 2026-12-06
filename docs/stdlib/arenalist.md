# arenalist

The `tt.datastruct.ArenaList` module provides `ArenaList<E>`, a list with a fixed capacity that can release every entry in one explicit `reset` operation.

```titrate
import tt::datastruct::ArenaList;
```

## API

| Signature | Description |
|---|---|
| `fn init(capacity: int)` | Create an empty arena list; throws if `capacity < 1`. |
| `add(value: E): bool` | Append `value`; returns `false` when the arena is full. |
| `get(index: int): E` | Element at `index`; throws if out of bounds. |
| `size(): int` | Number of stored elements. |
| `capacity(): int` | Maximum number of elements. |
| `reset(): void` | Drop all elements, keeping the capacity. |

## Example

```titrate
let list: ArenaList<int> = new ArenaList<int>(3);
list.add(10);
list.add(20);
list.add(30);

io::println(Boolean.toString(list.add(40)));  // false, full
io::println(Integer.toString(list.get(1)));   // 20

list.reset();
io::println(Integer.toString(list.size()));   // 0
list.add(7);
io::println(Integer.toString(list.get(0)));   // 7
```

## Notes

- Capacity is fixed at construction; `reset` reclaims all entries at once without shrinking it.
- Reading an out-of-range index throws `IndexError` rather than returning `null`.
