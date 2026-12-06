# deterministicmap

The `tt.datastruct.DeterministicMap` module provides `DeterministicMap<K, V>`, an insertion-ordered map whose iteration order is stable across runs.

```titrate
import tt::datastruct::DeterministicMap;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty map. |
| `put(key: K, value: V): void` | Insert or update; an existing key keeps its original position. |
| `get(key: K): V` | Value for `key`, or `null` if missing. |
| `containsKey(key: K): bool` | Check for a key. |
| `remove(key: K): void` | Remove a key; does nothing if absent. |
| `size(): int` | Number of entries. |
| `keys(): ArrayList<K>` | Keys in insertion order (a copy). |
| `values(): ArrayList<V>` | Values in key insertion order. |

## Example

```titrate
let m: DeterministicMap<string, int> = new DeterministicMap<string, int>();
m.put("a", 1);
m.put("b", 2);
m.put("c", 3);
m.put("b", 9);  // updates in place, order stays a, b, c

let keys: ArrayList<string> = m.keys();   // [a, b, c]
let values: ArrayList<int> = m.values();  // [1, 9, 3]

m.remove("b");
io::println(Integer.toString(m.size()));  // 2
```

## Notes

- Order is first-insertion order; updates do not move a key.
- `get` returns `null` for a missing key.
