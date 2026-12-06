# userlist

`tt.util.UserList` wraps an `ArrayList<Variant>` so it is easy to subclass and customise list-like behaviour.

```titrate
import tt.util.UserList;
```

## API

| Signature | Description |
|-----------|-------------|
| `new UserList()` | Wrap an empty list. |
| `initFromList(list: ArrayList<Variant>)` | Set the wrapped list. |
| `append(item: Variant): void` | Append an item. |
| `insert(index: int, item: Variant): void` | Insert at an index. |
| `pop(index: int): Variant` | Remove and return the item (negative index counts from the end). |
| `remove(item: Variant): bool` | Remove the first occurrence; whether removed. |
| `get(index: int): Variant` / `set(index: int, value: Variant): void` | Indexed access (negative indices supported). |
| `indexOf(item: Variant): int` | First index, or `-1`. |
| `count(item: Variant): int` | Occurrences. |
| `reverse(): void` | Reverse in place. |
| `sort(): void` | Sort in place. |
| `extend(other: UserList): void` | Append all items from another list. |
| `size(): int` / `isEmpty(): bool` | Size and emptiness. |
| `contains(item: Variant): bool` | Membership. |
| `clear(): void` | Remove everything. |
| `copy(): UserList` | Shallow copy. |

## Example

```titrate
import tt.util.UserList;

let ul = new UserList();
ul.append(3);
ul.append(1);
ul.append(2);
ul.sort();
io::println(Integer.toString(ul.get(0) as int)); // 1
ul.reverse();
io::println(Integer.toString(ul.get(0) as int)); // 3
```

## Notes

- `data` is a public field.
- Negative indices in `get`/`set`/`pop` are resolved relative to the end.
- Items are `Variant`.
