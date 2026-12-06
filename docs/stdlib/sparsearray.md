# sparsearray

The `tt.datastruct.SparseArray` module provides `SparseArray<E>`, an index-keyed array that stores only present entries and keeps insertion order.

```titrate
import tt::datastruct::SparseArray;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty sparse array. |
| `put(index: int, value: E): void` | Set `index`; a new index is appended to the order, an existing one keeps its position. |
| `get(index: int): E` | Value at `index`, or `null` if absent. |
| `contains(index: int): bool` | Check whether an index is present. |
| `remove(index: int): void` | Remove an index; does nothing if absent. |
| `size(): int` | Number of present entries. |
| `indices(): ArrayList<int>` | Index list in insertion order. |

## Example

```titrate
let a: SparseArray<string> = new SparseArray<string>();
a.put(5, "a");
a.put(-2, "neg");
a.put(1_000_000, "far");
a.put(5, "overwritten");

io::println(a.get(5));       // overwritten
io::println(a.get(6));       // null
let idx: ArrayList<int> = a.indices();  // [5, -2, 1000000]

a.remove(-2);
a.put(-2, "again");          // re-inserted at the end
```

## Notes

- Negative and very large indices are fine; no dense backing range is allocated.
- `indices` returns the internal order list, not a copy, so mutating it mutates the array's order.
- Re-inserting a removed index places it at the end of the order.
