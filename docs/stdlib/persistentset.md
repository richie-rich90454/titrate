# persistentset

The `tt.datastruct.PersistentSet` module provides `PersistentSet<E>`, an immutable set where every update returns a new version and leaves the previous one intact.

```titrate
import tt::datastruct::PersistentSet;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty persistent set. |
| `add(value: E): PersistentSet<E>` | Return a version containing `value`; returns `this` if already present. |
| `contains(value: E): bool` | Check membership. |
| `remove(value: E): PersistentSet<E>` | Return a version without `value`; returns `this` if absent. |
| `size(): int` | Number of elements. |
| `toList(): ArrayList<E>` | Copy the elements into a list. |

## Example

```titrate
let empty: PersistentSet<int> = new PersistentSet<int>();
let one: PersistentSet<int> = empty.add(1);
let many: PersistentSet<int> = one.add(2).add(3);

io::println(Integer.toString(empty.size()));  // 0, unchanged
io::println(Integer.toString(many.size()));   // 3

let less: PersistentSet<int> = many.remove(2);
io::println(Boolean.toString(less.contains(2)));  // false
io::println(Boolean.toString(many.contains(2)));  // true, old version intact
```

## Notes

- Sharing is snapshot-copying of the backing `ArrayList`, not subtree sharing: updates are O(n) in the set size.
- Membership uses the backing list's `contains`, so it is linear as well.
