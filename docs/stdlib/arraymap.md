# ArrayMap

Insertion-ordered map backed by parallel `ArrayList`s.

```titrate
import tt::datastruct::ArrayMap;
```

## API

| Signature | Description |
|---|---|
| `ArrayMap.init()` | Create an empty map. |
| `put(key: K, value: V): void` | Insert or update; an update keeps the original position. |
| `get(key: K): V` | Value for a key, or `null` if absent. |
| `containsKey(key: K): bool` | True if the key exists. |
| `remove(key: K): bool` | Remove a key; false if absent. |
| `size(): int` | Number of entries. |
| `isEmpty(): bool` | True when empty. |
| `keysList(): ArrayList<K>` | Copy of keys in insertion order. |
| `valuesList(): ArrayList<V>` | Copy of values in insertion order. |

## Example

```titrate
import tt::datastruct::ArrayMap;

let m: ArrayMap<string, int> = new ArrayMap<string, int>();
m.put("b", 2);
m.put("a", 1);
m.put("b", 20);
io::println(Integer.toString(m.get("b")));   // 20
io::println(m.keysList().get(0));             // b
io::println(Integer.toString(m.size()));      // 2
```

## Notes

- Lookup is a linear scan (`ArrayList.indexOf`), so `get`, `put` and `remove` are O(n).
- Updating an existing key does not change its order.
- `keysList` and `valuesList` return clones; mutating them does not affect the map.
- There is no iterator; iterate by index over `keysList()`.
