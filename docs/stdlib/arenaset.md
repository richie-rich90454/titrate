# arenaset

The `tt.datastruct.ArenaSet` module provides `ArenaSet<E>`, a set with a fixed capacity and a single explicit `reset` point that releases every member.

```titrate
import tt::datastruct::ArenaSet;
```

## API

| Signature | Description |
|---|---|
| `fn init(capacity: int)` | Create an empty arena set; throws if `capacity < 1`. |
| `add(value: E): bool` | Add `value`; returns `false` if it is a duplicate or the arena is full. |
| `contains(value: E): bool` | Check membership. |
| `size(): int` | Number of stored elements. |
| `reset(): void` | Remove all elements, keeping the capacity. |

## Example

```titrate
let set: ArenaSet<string> = new ArenaSet<string>(3);
set.add("a");
set.add("b");
set.add("c");

io::println(Boolean.toString(set.add("a")));  // false, duplicate
io::println(Boolean.toString(set.add("d")));  // false, full
io::println(Boolean.toString(set.contains("c")));  // true

set.reset();
io::println(Integer.toString(set.size()));  // 0
```

## Notes

- Membership is backed by a list, so `contains` and duplicate checks are linear.
- Capacity is fixed at construction and preserved across `reset`.
