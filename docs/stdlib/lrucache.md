# lrucache

`tt.util.LRUCache<K, V>` is a fixed-capacity map that evicts the least recently used entry. It tracks hit/miss counts and exposes a hit rate.

```titrate
import tt.util.LRUCache;
```

## API

| Signature | Description |
|-----------|-------------|
| `new LRUCache<K, V>(capacity: int)` | Create a cache (`capacity < 1` becomes 1). |
| `size(): int` | Number of entries. |
| `isEmpty(): bool` | Whether the cache is empty. |
| `contains(key: K): bool` | Whether a key is present. |
| `get(key: K): V` | Return the value on a hit (refreshing recency), else `null`. |
| `peek(key: K): V` | Read without affecting recency or counters. |
| `put(key: K, value: V): void` | Insert/update, evicting the LRU entry on overflow. |
| `hitRate(): double` | Hits / (hits + misses); `0.0` when no accesses. |
| `clear(): void` | Remove everything and reset counters. |

## Example

```titrate
import tt.util.LRUCache;

let cache = new LRUCache<string, int>(2);
cache.put("a", 1);
cache.put("b", 2);
cache.get("a");        // hit: "a" is now most-recent
cache.put("c", 3);     // evicts "b"

io::println(cache.contains("a") ? "yes" : "no"); // yes
io::println(cache.contains("b") ? "yes" : "no"); // no
io::println(Double.toString(cache.hitRate()));
```

## Notes

- `hits` and `misses` are public fields; `peek` does not change them.
- Updating an existing key also promotes it to most-recently-used.
- Recency is maintained in an `ArrayList`, so `get`/`put` are O(n) in capacity.
