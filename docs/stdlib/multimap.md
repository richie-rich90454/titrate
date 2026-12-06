# multimap

`tt.util.MultiMap<K, V>` maps each key to a list of values. A key may hold any number of values, including duplicates.

```titrate
import tt.util.MultiMap;
```

## API

| Signature | Description |
|-----------|-------------|
| `new MultiMap<K, V>()` | Create an empty multimap. |
| `add(key: K, value: V): void` | Append a value, creating the bucket on first use. |
| `get(key: K): ArrayList<V> ` | Values for a key, or an empty list. |
| `count(key: K): int` | Number of values under a key. |
| `remove(key: K, value: V): bool` | Remove one occurrence; whether removed. |
| `removeKey(key: K): ArrayList<V>` | Remove and return every value for a key. |
| `containsKey(key: K): bool` | Whether a key exists. |
| `keys(): ArrayList<K>` | All keys. |
| `size(): int` | Number of keys. |
| `totalValues(): int` | Total values across all keys. |
| `clear(): void` | Remove everything. |

## Example

```titrate
import tt.util.MultiMap;

let mm = new MultiMap<string, int>();
mm.add("a", 1);
mm.add("a", 2);
mm.add("b", 3);

io::println(Integer.toString(mm.count("a")));   // 2
io::println(Integer.toString(mm.totalValues())); // 3
mm.remove("a", 1);
io::println(Integer.toString(mm.count("a")));   // 1
```

## Notes

- `remove` deletes the key entirely when its bucket becomes empty.
- `get` returns a fresh empty list for absent keys rather than `null`.
- `map` is a public field.
