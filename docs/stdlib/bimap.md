# BiMap

A one-to-one map: every value maps back to exactly one key. Setting a key
replaces its old value, and setting a value removes any earlier key that held
it, so the forward and reverse views stay consistent.

```titrate
import tt::util::BiMap;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init()` | Create an empty bijection |
| `put` | `put(key: K, value: V): void` | Insert or replace an association |
| `get` | `get(key: K): V` | Value for a key |
| `getKey` | `getKey(value: V): K` | Key for a value |
| `containsKey` | `containsKey(key: K): bool` | Key membership |
| `containsValue` | `containsValue(value: V): bool` | Value membership |
| `remove` | `remove(key: K): void` | Drop a key and its value |
| `size` | `size(): int` | Number of associations |
| `isEmpty` | `isEmpty(): bool` | Whether empty |
| `clear` | `clear(): void` | Remove everything |

## Example

```titrate
import tt::util::BiMap;

let map = new BiMap<string, int>();
map.put("one", 1);
map.put("two", 2);

io::println(Integer.toString(map.get("one")));   // 1
io::println(map.getKey(2));                      // two

map.put("two", 1);                               // value 1 moves from "one"
io::println(Boolean.toString(map.containsKey("one"))); // false
io::println(Integer.toString(map.size()));       // 1
```

## Notes

- `put` maintains the bijection by evicting the previous value of the key and
  the previous key of the value.
- `get`/`getKey` return `null` when absent.
- `remove` removes both directions for the given key; removing a missing key is
  a no-op.
