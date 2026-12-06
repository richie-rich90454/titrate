# BloomFilterExt

A counting Bloom filter with deletable entries. Unlike a bit-set Bloom filter, each slot is an integer counter: insertion adds to every hashed slot, removal subtracts (never below zero), and `contains` requires all counters to be positive.

```titrate
import tt::datastruct::BloomFilterExt;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(capacity: int, numHashes: int)` | Create; both arguments clamp to at least 1. |
| `add` | `add(s: string): void` | Increment the slots for a string. |
| `remove` | `remove(s: string): void` | Decrement the slots, never below zero. |
| `contains` | `contains(s: string): bool` | True when all slots are positive. |
| `estimateCount` | `estimateCount(s: string): int` | Minimum slot count (lower bound on insertions). |
| `indexAt` | `indexAt(s: string, hashIndex: int): int` | Slot for a hash index. |
| `capacity` | `capacity(): int` | Number of counter slots. |

## Example

```titrate
let f: BloomFilterExt = new BloomFilterExt(8, 2);
f.add("a");
f.add("a");
f.add("b");

io::println(Integer.toString(f.estimateCount("a"))); // 2
io::println(Boolean.toString(f.contains("b")));      // true

f.remove("a");
io::println(Integer.toString(f.estimateCount("a"))); // 1
```

## Notes

- Counters are shared between values, so removing one value can invalidate another that collided with it (a documented limitation of counting filters).
- `estimateCount` is a lower bound, not an exact count.
- False positives remain possible; false negatives can appear after over-removal.
