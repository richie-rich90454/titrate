# ArenaMap

A map whose entry slots are carved from an owned monotonic buffer. Each entry
consumes two arena units (key slot and value slot); when the arena is exhausted
`put` fails without storing anything. `reset` rewinds the arena and invalidates
every entry.

```titrate
import tt::datastruct::ArenaMap;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init(capacity: int)` | Create a map backed by an arena of `capacity` units |
| `put` | `put(key: K, value: V): bool` | Insert or update; false when the arena is full |
| `get` | `get(key: K): V` | Value for key, or `null` |
| `remove` | `remove(key: K): void` | Drop the logical entry (space is not reclaimed) |
| `contains` | `contains(key: K): bool` | Whether the key is present |
| `size` | `size(): int` | Number of live entries |
| `arenaUsed` | `arenaUsed(): int` | Arena units consumed |
| `arenaCapacity` | `arenaCapacity(): int` | Total arena units |
| `reset` | `reset(): void` | Rewind the arena and clear all entries |

## Example

```titrate
import tt::datastruct::ArenaMap;

let m = new ArenaMap<string, int>(8);
m.put("a", 1);
m.put("b", 2);
m.put("a", 99);                       // update reuses the slot
io::println(Integer.toString(m.get("a")));   // 99
io::println(Integer.toString(m.arenaUsed())); // 4

m.remove("a");                       // slot is not reclaimed
io::println(Boolean.toString(m.contains("a"))); // false
m.reset();                           // arena rewound
```

## Notes

- Each new key costs two arena units; updating an existing key costs nothing.
- `remove` frees only the logical entry: `arenaUsed` does not decrease until
  `reset`.
- `put` returns `false` and leaves the map unchanged when the arena cannot
  supply a fresh slot.
- `get` returns `null` for a missing key, so `V` must tolerate null or callers
  must check `contains` first.
