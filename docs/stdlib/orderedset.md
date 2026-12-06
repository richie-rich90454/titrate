# orderedset

The `tt.datastruct.OrderedSet` module provides `OrderedSet<E>`, a set kept sorted by a caller-supplied comparator while membership stays hash-based.

```titrate
import tt::datastruct::OrderedSet;
```

## API

| Signature | Description |
|---|---|
| `fn init(compare: fn(E, E): int)` | Create an empty set ordered by `compare`. |
| `add(value: E): bool` | Insert in sorted position; returns false if already present. |
| `remove(value: E): bool` | Remove a value; returns false if absent. |
| `contains(value: E): bool` | Hash-based membership check. |
| `size(): int` | Number of elements. |
| `isEmpty(): bool` | True when empty. |
| `first(): E` | Smallest element, or `null`. |
| `last(): E` | Largest element, or `null`. |
| `at(index: int): E` | Element at sorted position, or `null` if out of range. |
| `elements(): ArrayList<E>` | Sorted elements as a copy. |

## Example

```titrate
let cmp: fn(int, int): int = fn(a: int, b: int): int { return a - b; };
let s: OrderedSet<int> = new OrderedSet<int>(cmp);
s.add(5);
s.add(1);
s.add(9);
s.add(3);

io::println(Integer.toString(s.first()));  // 1
io::println(Integer.toString(s.last()));   // 9
io::println(Integer.toString(s.at(1)));    // 3
io::println(Boolean.toString(s.add(3)));   // false, duplicate

let order: ArrayList<int> = s.elements();  // [1, 3, 5, 9]
```

## Notes

- The comparator defines order; it should be consistent with equality for correct de-duplication.
- Insertions shift the sorted list, so `add` and `remove` are O(n) after the binary search.
