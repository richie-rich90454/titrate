# persistentmap

`tt.util.PersistentMap` is an immutable map: `put` and `remove` return a new map and leave the original unchanged.

```titrate
import tt.util.PersistentMap;
```

## API

| Signature | Description |
|-----------|-------------|
| `new PersistentMap()` | Create an empty map. |
| `size(): int` | Number of entries. |
| `get(key: Variant): Variant` | Value for `key`, or `null`. |
| `containsKey(key: Variant): bool` | Whether `key` is present. |
| `put(key: Variant, value: Variant): PersistentMap` | New map with the entry added/updated. |
| `remove(key: Variant): PersistentMap` | New map without `key`. |
| `isEmpty(): bool` | Whether empty. |

Module-level:

| Signature | Description |
|-----------|-------------|
| `emptyPersistentMap(): PersistentMap` | Create an empty map. |

## Example

```titrate
import tt.util.PersistentMap;

let m0 = emptyPersistentMap();
let m1 = m0.put("a", 1);
let m2 = m1.put("b", 2);

io::println(Integer.toString(m0.size())); // 0 (unchanged)
io::println(Integer.toString(m2.size())); // 2
io::println(Integer.toString(m1.get("a") as int)); // 1
```

## Notes

- Despite the name, `put`/`remove` copy every entry into a new backing `HashMap`; there is no structural sharing, so each update is O(n).
- Keys and values are `Variant`.
- `data` is a public field; mutating it breaks immutability.
