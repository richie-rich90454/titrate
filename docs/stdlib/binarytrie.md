# BinaryTrie

A binary trie over fixed-width non-negative integer keys, storing generic
values. The key width (1 to 16 bits) is fixed at construction and bounds the
valid key range.

```titrate
import tt::datastruct::BinaryTrie;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `init` | `init(width: int)` | Create a trie for `width`-bit keys (clamped to 1..16) |
| `put` | `put(key: int, value: T): void` | Insert or update a key |
| `get` | `get(key: int): T` | Value for a key, or `null` |
| `contains` | `contains(key: int): bool` | Whether a key exists |
| `remove` | `remove(key: int): bool` | Delete a key; true if it existed |
| `size` | `size(): int` | Number of stored keys |
| `width` | `width(): int` | Configured key width |

## Example

```titrate
import tt::datastruct::BinaryTrie;

let t = new BinaryTrie<string>(3);   // keys 0..7
t.put(5, "five");
t.put(0, "zero");
t.put(7, "seven");

io::println(t.get(5));                         // five
io::println(Boolean.toString(t.contains(7)));  // true
io::println(Integer.toString(t.size()));       // 3
t.remove(0);
```

## Notes

- Valid keys are `0 .. (1 << width) - 1`; `put`, `get`, `contains`, and `remove`
  silently reject out-of-range keys (`put` ignores them, `get` returns `null`,
  the others return false).
- `width` is clamped to at least 1 and at most 16.
- `put` on an existing key overwrites its value without changing `size`.
- `get` returns `null` for a missing key.
