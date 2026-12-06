# orderedmultiset

The `tt.datastruct.OrderedMultiSet` module provides `OrderedMultiSet<E>`, a multiset that counts duplicates and keeps first-seen order.

```titrate
import tt::datastruct::OrderedMultiSet;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty multiset. |
| `add(value: E): void` | Add one occurrence. |
| `count(value: E): int` | Number of occurrences, or `0` if absent. |
| `remove(value: E): void` | Remove one occurrence; drops the value when its count reaches zero. |
| `elements(): ArrayList<E>` | One entry per occurrence, grouped by first-seen order. |
| `size(): int` | Total number of occurrences. |

## Example

```titrate
let s: OrderedMultiSet<string> = new OrderedMultiSet<string>();
s.add("a");
s.add("b");
s.add("a");
s.add("c");
s.add("b");

io::println(Integer.toString(s.count("a")));  // 2
let elems: ArrayList<string> = s.elements();  // [a, a, b, b, c]

s.remove("a");
io::println(Integer.toString(s.count("a")));  // 1
io::println(Integer.toString(s.size()));      // 4
```

## Notes

- `elements` and `size` both rebuild the full occurrence list, so `size` is O(n).
- Removing a value that is absent does nothing.
