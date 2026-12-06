# BloomFilter

A probabilistic set backed by a `BitSet`. Insertion sets `k` bits derived from two independent polynomial string hashes (double hashing); membership requires all `k` bits to be set. False negatives never occur, but false positives are possible.

```titrate
import tt::util::BloomFilter;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(size: int, numHashes: int)` | Create a filter; both arguments clamp to at least 1. |
| `add` | `add(s: string): void` | Insert a string. |
| `contains` | `contains(s: string): bool` | True if the string may be present. |
| `clear` | `clear(): void` | Reset every bit. |
| `bitCount` | `bitCount(): int` | Number of bits currently set. |
| `hash1` | `hash1(s: string): int` | First hash (base 31). |
| `hash2` | `hash2(s: string): int` | Second hash (base 131, forced odd). |
| `indexAt` | `indexAt(h1: int, h2: int, i: int): int` | Bit position for hash index `i`. |
| `bloomFilter` | `bloomFilter(size: int): BloomFilter` | Top-level factory with 3 hashes. |

## Example

```titrate
let filter: BloomFilter = bloomFilter(4096);
filter.add("alpha");
filter.add("beta");

io::println(Boolean.toString(filter.contains("alpha"))); // true
io::println(Boolean.toString(filter.contains("beta")));  // true
io::println(Boolean.toString(filter.contains("zzz")));   // false (usually)

filter.clear();
io::println(Integer.toString(filter.bitCount())); // 0
```

## Notes

- `contains()` can return true for a value never added (false positive); it never returns false for a value that was added.
- `size` and `numHashes` are public fields.
- There is no removal.
- `bloomFilter(size)` is a convenience constructor using three hash functions.
