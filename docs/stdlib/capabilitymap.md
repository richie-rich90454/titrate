# capabilitymap

The `tt.datastruct.CapabilityMap` module provides `CapabilityMap<K, V>`, a map where each keyed value carries its own capability string and reads must present a matching capability.

```titrate
import tt::datastruct::CapabilityMap;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty capability map. |
| `put(key: K, value: V, capability: string): void` | Store `value` under `key`, guarded by `capability`. |
| `get(key: K, required: string): V` | Value for `key` if its capability equals `required`; otherwise `null`. |
| `capabilityOf(key: K): string` | Capability recorded for `key`, or `null` if missing. |
| `size(): int` | Number of entries. |

## Example

```titrate
let map: CapabilityMap<string, string> = new CapabilityMap<string, string>();
map.put("a", "alpha", "read");
map.put("b", "beta", "secret");

io::println(map.get("b", "secret"));  // beta
io::println(map.get("b", "read"));    // null, wrong capability
io::println(map.get("z", "read"));    // null, missing key
io::println(map.capabilityOf("a"));   // read
```

## Notes

- Capabilities are plain strings compared by equality; there is no hierarchy.
- A denied or missing read returns `null` rather than throwing.
