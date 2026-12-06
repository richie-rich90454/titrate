# BulkOps

Single-pass bulk operations over `ArrayList`. The hash-based helpers (`bulkDistinct`, `bulkGroupBy`) avoid the quadratic membership scans a naive implementation would need, and every function preserves input order where it matters.

```titrate
import tt::datastruct::BulkOps;
import tt::util::ArrayList;
import tt::util::HashMap;
```

## API

| Function | Signature | Description |
|---|---|---|
| `bulkMap` | `bulkMap<T, R>(list: ArrayList<T>, f: fn(T): R): ArrayList<R>` | Apply `f`, preserving order. |
| `bulkFilter` | `bulkFilter<T>(list: ArrayList<T>, pred: fn(T): bool): ArrayList<T>` | Keep accepted elements. |
| `bulkFold` | `bulkFold<T, R>(list: ArrayList<T>, initial: R, f: fn(R, T): R): R` | Left fold. |
| `bulkPartition` | `bulkPartition<T>(list: ArrayList<T>, pred: fn(T): bool): (ArrayList<T>, ArrayList<T>)` | Split into (accepted, rejected). |
| `bulkGroupBy` | `bulkGroupBy<K, V>(list: ArrayList<V>, keyFn: fn(V): K): HashMap<K, ArrayList<V>>` | Group by derived key. |
| `bulkFlatten` | `bulkFlatten<T>(lists: ArrayList<ArrayList<T>>): ArrayList<T>` | Concatenate nested lists. |
| `bulkDistinct` | `bulkDistinct<T>(list: ArrayList<T>): ArrayList<T>` | First occurrences, in order. |
| `bulkChunk` | `bulkChunk<T>(list: ArrayList<T>, chunkSize: int): ArrayList<ArrayList<T>>` | Fixed-size chunks. |

## Example

```titrate
let nums: ArrayList<int> = new ArrayList<int>();
nums.add(1); nums.add(2); nums.add(3); nums.add(2);

let twice: fn(int): int = fn(x: int): int { return x * 2; };
let doubled: ArrayList<int> = bulkMap<int, int>(nums, twice);
io::println(Integer.toString(doubled.get(0))); // 2

let unique: ArrayList<int> = bulkDistinct<int>(nums);
io::println(Integer.toString(unique.size())); // 3

let chunks: ArrayList<ArrayList<int>> = bulkChunk<int>(nums, 3);
io::println(Integer.toString(chunks.size())); // 2
```

## Notes

- `bulkChunk` with a non-positive chunk size returns an empty list.
- `bulkGroupBy` preserves input order within each group.
- `bulkDistinct` keeps the first occurrence of each element in its original position.
