# CapabilityCollection

An ordered collection whose elements each carry a required capability. A caller may read an element with the collection capability (master key) or with that element's own capability; anything else is denied with an explicit error rather than silently returning no access.

```titrate
import tt::datastruct::CapabilityCollection;
import tt::util::ArrayList;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init()` | Create an empty collection. |
| `withCapability` | `withCapability(capability: string): void` | Set the master capability. |
| `add` | `add(value: V, requiredCapability: string): void` | Append an element and its required capability. |
| `get` | `get(index: int, callerCapability: string): V` | Read an element; throws when denied. |
| `contains` | `contains(value: V, callerCapability: string): bool` | Search; throws when the match is denied. |
| `size` | `size(): int` | Number of elements. |
| `filterByCapability` | `filterByCapability(callerCapability: string): ArrayList<V>` | Elements the caller can read. |
| `capabilityOf` | `capabilityOf(index: int): string` | Required capability at an index, or null. |

## Example

```titrate
let c: CapabilityCollection<string> = new CapabilityCollection<string>();
c.withCapability("admin");
c.add("alpha", "read");
c.add("beta", "secret");

io::println(c.get(0, "read"));    // alpha
io::println(c.get(1, "admin"));   // beta (master key)
io::println(c.get(1, "secret"));  // beta

// c.get(1, "read") throws "CapabilityDenied: ..."
```

## Notes

- Access is granted only when the caller presents the master capability or the element's own capability; an empty caller capability is always denied.
- `get` on an out-of-range index returns null instead of throwing.
- After changing the master capability, the old one no longer grants access.
- `contains` throws if the value exists but the caller cannot read it.
