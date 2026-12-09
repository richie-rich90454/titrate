# sortedlist

`tt.util.SortedList<T>` is an `ArrayList` kept in ascending order. Insert and removal use binary search, so locating a value is O(log n) while shifting remains O(n).

```titrate
import tt.util.SortedList;
```

## API

| Signature | Description |
|-----------|-------------|
| `new SortedList<T>()` | Empty list using the default `<`/`>` comparator. |
| `initWithComparator(comparator: fn(T, T): int)` | Reset with a custom comparator. |
| `lowerBound(value: T): int` | First index whose value is not less than `value`. |
| `insert(value: T): void` | Insert keeping order. |
| `indexOf(value: T): int` | Index of `value`, or `-1`. |
| `contains(value: T): bool` | Whether `value` is present. |
| `remove(value: T): bool` | Remove one occurrence; returns whether removed. |
| `get(index: int): T` | Item at `index`. |
| `size(): int` | Number of items. |
| `isEmpty(): bool` | Whether empty. |
| `clear(): void` | Remove all items. |

## Example

```titrate
import tt.util.SortedList;

let list = new SortedList<int>();
list.insert(5); list.insert(1); list.insert(3);

io::println(Integer.toString(list.get(0)));  // 1
io::println(Integer.toString(list.indexOf(3))); // 1
list.remove(3);
io::println(list.contains(3) ? "yes" : "no"); // no
```

## Notes

- The default comparator relies on the generic `<`/`>` operators.
- Duplicates are allowed; `indexOf`/`remove` act on the first match.
- `initWithComparator` discards any existing items.
- `items` is a public field; bypassing `insert` can break ordering.
