# capabilityset

The `tt.datastruct.CapabilitySet` module provides `CapabilitySet<E>`, a set where each member carries its own capability string and membership checks must present a matching capability.

```titrate
import tt::datastruct::CapabilitySet;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty capability set. |
| `add(value: E, capability: string): void` | Add `value` guarded by `capability`; re-adding replaces its capability. |
| `contains(value: E, required: string): bool` | True only if `value` is present with capability `required`. |
| `size(): int` | Number of members. |

## Example

```titrate
let set: CapabilitySet<string> = new CapabilitySet<string>();
set.add("alpha", "read");
set.add("beta", "secret");

io::println(Boolean.toString(set.contains("beta", "secret")));  // true
io::println(Boolean.toString(set.contains("beta", "read")));    // false
io::println(Boolean.toString(set.contains("delta", "read")));   // false
```

## Notes

- Capabilities are plain strings compared by equality; there is no hierarchy.
- A member is uniquely identified by its value, so a later `add` with the same value overwrites the capability.
