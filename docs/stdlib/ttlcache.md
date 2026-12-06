# ttlcache

`tt.util.TtlCache` stores string values with an expiry timestamp. Time is passed in explicitly by the caller, so cache behaviour is deterministic and testable.

```titrate
import tt.util.TtlCache;
```

## API

| Signature | Description |
|-----------|-------------|
| `new TtlCache()` | Create an empty cache. |
| `put(key: string, value: string, ttlMs: long, nowMs: long): void` | Store `value` expiring at `nowMs + ttlMs`. |
| `get(key: string, nowMs: long): string` | Return the value, or `null` if missing/expired. |
| `contains(key: string, nowMs: long): bool` | Whether a live entry exists. |
| `remove(key: string): void` | Delete an entry. |
| `purge(nowMs: long): int` | Remove all expired entries; returns how many. |
| `size(): int` | Number of stored entries (including expired ones not yet purged). |
| `clear(): void` | Remove everything. |

## Example

```titrate
import tt.util.TtlCache;

let cache = new TtlCache();
cache.put("a", "1", 10L, 100L);

io::println(cache.get("a", 105L));  // 1
io::println(cache.get("a", 110L));  // null (expired)
io::println(Integer.toString(cache.purge(120L)));
```

## Notes

- An entry expires when `nowMs >= expiry`, i.e. at exactly the expiry time.
- `get` on an expired key removes it and returns `null`.
- `size()` counts expired-but-unpurged entries; `purge` is what actually reclaims them.
