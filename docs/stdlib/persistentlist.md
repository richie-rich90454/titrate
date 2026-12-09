# persistentlist

`tt.util.PersistentList` is an immutable list: `append` and `prepend` return a new list and leave the original unchanged.

```titrate
import tt.util.PersistentList;
```

## API

| Signature | Description |
|-----------|-------------|
| `new PersistentList()` | Create an empty list. |
| `size(): int` | Number of items. |
| `get(index: int): Variant` | Item at `index`. |
| `append(value: Variant): PersistentList` | New list with `value` at the end. |
| `prepend(value: Variant): PersistentList` | New list with `value` at the front. |
| `isEmpty(): bool` | Whether empty. |

Module-level:

| Signature | Description |
|-----------|-------------|
| `emptyPersistentList(): PersistentList` | Create an empty list. |

## Example

```titrate
import tt.util.PersistentList;

let l0 = emptyPersistentList();
let l1 = l0.append(1).append(2);
let l2 = l1.prepend(0);

io::println(Integer.toString(l0.size())); // 0
io::println(Integer.toString(l2.size())); // 3
io::println(Integer.toString(l2.get(0) as int)); // 0
```

## Notes

- Each `append`/`prepend` copies all existing items into a new `ArrayList`; updates are O(n), not structurally shared.
- Items are `Variant`.
- `items` is a public field; mutating it breaks immutability.
