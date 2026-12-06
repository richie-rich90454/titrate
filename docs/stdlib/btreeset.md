# BTreeSet

An ordered set of `int` values backed by a `BTree`. Elements are kept unique and sorted, so `first()`/`last()` and `toArray()` are cheap and ordered.

```titrate
import tt::datastruct::BTreeSet;
import tt::util::ArrayList;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(order: int)` | Create with the given B-tree order. |
| `add` | `add(value: int): void` | Insert a value; duplicates are ignored. |
| `contains` | `contains(value: int): bool` | Membership test. |
| `remove` | `remove(value: int): bool` | Remove a value; false if absent. |
| `size` | `size(): int` | Number of elements. |
| `isEmpty` | `isEmpty(): bool` | True when empty. |
| `first` | `first(): int` | Smallest element, or -1 when empty. |
| `last` | `last(): int` | Largest element, or -1 when empty. |
| `toArray` | `toArray(): ArrayList<int>` | All elements in ascending order. |

## Example

```titrate
let set: BTreeSet = new BTreeSet(4);
set.add(7);
set.add(2);
set.add(9);
set.add(2); // duplicate ignored

io::println(Integer.toString(set.size()));   // 3
io::println(Integer.toString(set.first()));  // 2
io::println(Integer.toString(set.last()));   // 9
```

## Notes

- Only `int` elements are supported.
- `first`/`last` return -1 on an empty set, which is also a valid element value.
- `add` of an existing value is a no-op.
