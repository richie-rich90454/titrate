# sortedmultimap

The `tt.datastruct.SortedMultiMap` module provides `SortedMultiMap<K, V>`, a map that keeps keys sorted while storing every value for a key.

```titrate
import tt::datastruct::SortedMultiMap;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty sorted multi-map. |
| `put(key: K, value: V): void` | Insert `value` under `key`, creating the key in sorted position if new. |
| `get(key: K): ArrayList<V>` | Values for `key`, or an empty list if absent. |
| `keys(): ArrayList<K>` | Sorted keys (a copy). |
| `size(): int` | Number of distinct keys. |

## Example

```titrate
let m: SortedMultiMap<int, string> = new SortedMultiMap<int, string>();
m.put(2, "two");
m.put(1, "one");
m.put(3, "three");
m.put(2, "second two");

let keys: ArrayList<int> = m.keys();    // [1, 2, 3]
let twos: ArrayList<string> = m.get(2); // [two, second two]
io::println(Integer.toString(m.size()));  // 3
```

## Notes

- Key ordering relies on `<` on `K`; use comparable key types such as `int` or `string`.
- `size` counts distinct keys, not stored values.
- `get` returns the map's stored bucket for an existing key (an empty new list when missing), so mutating it mutates the map.
