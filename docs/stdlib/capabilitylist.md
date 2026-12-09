# capabilitylist

The `tt.datastruct.CapabilityList` module provides `CapabilityList<E>`, a list where every element carries its own capability string and reads must present a matching capability.

```titrate
import tt::datastruct::CapabilityList;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty capability list. |
| `add(value: E, capability: string): void` | Append a value guarded by `capability`. |
| `get(index: int, required: string): E` | Value at `index` if its capability equals `required`; otherwise `null`. |
| `size(): int` | Number of elements. |
| `capabilityAt(index: int): string` | Capability of the element at `index`, or `null` if out of range. |

## Example

```titrate
let list: CapabilityList<string> = new CapabilityList<string>();
list.add("alpha", "read");
list.add("beta", "secret");

io::println(list.get(1, "secret"));  // beta
io::println(list.get(1, "read"));    // null, wrong capability
io::println(list.capabilityAt(1));   // secret
```

## Notes

- Capabilities are plain strings compared by equality; there is no hierarchy or inheritance.
- A denied or out-of-range read returns `null` rather than throwing.
