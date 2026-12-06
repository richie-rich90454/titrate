# ordereddict

`tt.util.OrderedDict<K, V>` is a `HashMap` that also preserves key insertion order.

```titrate
import tt.util.OrderedDict;
```

## API

| Signature | Description |
|-----------|-------------|
| `new OrderedDict<K, V>()` | Create an empty ordered map. |
| `put(key: K, value: V): void` | Insert/update; new keys go to the end. |
| `get(key: K): V` | Value for `key`. |
| `getOrDefault(key: K, defaultValue: V): V` | Value or default. |
| `containsKey(key: K): bool` | Whether `key` is present. |
| `remove(key: K): void` | Remove a key and its order entry. |
| `size(): int` | Number of entries. |
| `isEmpty(): bool` | Whether empty. |
| `keys(): ArrayList<K>` | Keys in order. |
| `values(): ArrayList<V>` | Values in key order. |
| `entries(): ArrayList<(K, V)>` | Key/value tuples in order. |
| `clear(): void` | Remove everything. |
| `putIfAbsent(key: K, value: V): V` | Insert if absent; returns the stored value. |
| `forEach(fn: fn(K, V): void): void` | Call `fn` for each entry in order. |
| `clone(): OrderedDict<K, V>` | Shallow copy. |
| `toString(): string` | `OrderedDict({k: v, ...})`. |
| `iterator(): ArrayListIterator<K>` | Iterator over keys. |
| `moveToEnd(key: K): void` | Move an existing key to the end. |
| `popItem(last: bool): (K, V)` | Remove and return the first/last entry; `null` when empty. |

## Example

```titrate
import tt.util.OrderedDict;

let d = new OrderedDict<string, int>();
d.put("a", 1);
d.put("b", 2);
d.put("a", 10);      // updates value, keeps position

let keys = d.keys(); // [a, b]
d.moveToEnd("a");    // keys now [b, a]
io::println(Integer.toString(d.get("a"))); // 10
```

## Notes

- Updating an existing key does not change its position; use `moveToEnd` for that.
- `popItem` returns `null` when the map is empty, despite the tuple return type.
- Construction uses `fn OrderedDict()` as the constructor.
