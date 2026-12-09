# BloomFilterExt2

A generic counting Bloom filter. A caller-supplied key function maps each `T` to a string, counters allow removal, and `contains` requires all hashed slots to be positive. It is the generic counterpart of `BloomFilterExt`.

```titrate
import tt::datastruct::BloomFilterExt2;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(capacity: int, numHashes: int, keyFn: fn(T): string)` | Create; capacity and hashes clamp to at least 1. |
| `add` | `add(item: T): void` | Increment the slots for an item. |
| `remove` | `remove(item: T): void` | Decrement the slots, never below zero. |
| `contains` | `contains(item: T): bool` | True when all slots are positive. |
| `estimateCount` | `estimateCount(item: T): int` | Minimum slot count. |
| `capacity` | `capacity(): int` | Number of counter slots. |

## Example

```titrate
let id: fn(string): string = fn(s: string): string { return s; };
let f: BloomFilterExt2<string> = new BloomFilterExt2<string>(16, 3, id);

f.add("alpha");
f.add("alpha");
io::println(Integer.toString(f.estimateCount("alpha"))); // 2
io::println(Boolean.toString(f.contains("alpha")));      // true

f.remove("alpha");
io::println(Integer.toString(f.estimateCount("alpha"))); // 1
```

## Notes

- Collisions between distinct keys can cause removals to invalidate other entries.
- `estimateCount` is a lower bound on the number of insertions.
- The key function is stored at construction and used for every operation.
