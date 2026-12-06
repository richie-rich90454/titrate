# AtomicCounterMap

Named integer counters where a missing name starts at zero.

```titrate
import tt::datastruct::AtomicCounterMap;
```

## API

| Signature | Description |
|---|---|
| `AtomicCounterMap.init()` | Create an empty counter map. |
| `increment(name: string): int` | Add 1 and return the new value. |
| `decrement(name: string): int` | Subtract 1 and return the new value. |
| `add(name: string, delta: int): int` | Add `delta` and return the new value. |
| `get(name: string): int` | Current value, or 0 if absent. |
| `contains(name: string): bool` | True if the name has been written. |
| `remove(name: string): bool` | Remove a name; false if absent. |
| `size(): int` | Number of tracked names. |
| `isEmpty(): bool` | True when no names are tracked. |
| `clear(): void` | Remove all names. |

## Example

```titrate
import tt::datastruct::AtomicCounterMap;

let m: AtomicCounterMap = new AtomicCounterMap();
io::println(Integer.toString(m.increment("hits")));    // 1
io::println(Integer.toString(m.increment("hits")));    // 2
io::println(Integer.toString(m.decrement("misses")));  // -1
io::println(Integer.toString(m.get("absent")));        // 0
```

## Notes

- Despite the name, this is a deterministic single-threaded emulation over a `HashMap`; add locking before sharing one instance across threads.
- `get` returns 0 for a missing name; counters may go negative.
- `increment`, `decrement` and `add` return the new value.
- `remove` returns false when the name is absent.
