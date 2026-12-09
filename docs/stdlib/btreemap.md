# BTreeMap

An ordered `int`-keyed map: a `BTree` maintains key order while a hash map stores the values. Iteration over `keys()` is therefore sorted, and first/last keys are cheap.

```titrate
import tt::datastruct::BTreeMap;
import tt::util::ArrayList;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(order: int)` | Create with the given B-tree order. |
| `put` | `put(key: int, value: V): void` | Insert or overwrite a value. |
| `get` | `get(key: int): V` | Value for a key, or null. |
| `containsKey` | `containsKey(key: int): bool` | Key membership. |
| `remove` | `remove(key: int): bool` | Remove a key; false if absent. |
| `size` | `size(): int` | Number of entries. |
| `isEmpty` | `isEmpty(): bool` | True when empty. |
| `firstKey` | `firstKey(): int` | Smallest key, or -1 when empty. |
| `lastKey` | `lastKey(): int` | Largest key, or -1 when empty. |
| `keys` | `keys(): ArrayList<int>` | Keys in ascending order. |

## Example

```titrate
let map: BTreeMap<string> = new BTreeMap<string>(4);
map.put(3, "three");
map.put(1, "one");
map.put(2, "two");

io::println(map.get(1));          // one
io::println(map.get(4) == null ? "missing" : "present");

let keys: ArrayList<int> = map.keys();
io::println(Integer.toString(keys.get(0))); // 1
io::println(Integer.toString(map.lastKey())); // 3
```

## Notes

- Keys are `int` only.
- `get` returns null for a missing key, so a null value is indistinguishable from absence.
- `firstKey`/`lastKey` return -1 on an empty map.
- Overwriting an existing key updates the value without changing the key order.
