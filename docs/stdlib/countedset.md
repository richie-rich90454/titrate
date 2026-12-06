# countedset

The `tt.datastruct.CountedSet` module provides `CountedSet<E>`, a set with per-value occurrence counts and first-seen ordering of distinct values.

```titrate
import tt::datastruct::CountedSet;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty counted set. |
| `add(value: E): int` | Add one occurrence; returns the new count. |
| `remove(value: E): bool` | Remove one occurrence; returns false when absent. |
| `count(value: E): int` | Occurrences of a value, or `0`. |
| `contains(value: E): bool` | True when the value has at least one occurrence. |
| `distinct(): int` | Number of distinct values. |
| `total(): int` | Total occurrences across all values. |
| `elements(): ArrayList<E>` | Distinct values in first-seen order (a copy). |
| `at(index: int): E` | Distinct value at `index`, or `null` if out of range. |
| `mostCommon(): E` | Highest-count value, ties keeping first-seen order; `null` when empty. |
| `clear(): void` | Remove everything. |

## Example

```titrate
let s: CountedSet<string> = new CountedSet<string>();
s.add("a");
s.add("a");
s.add("b");
io::println(Integer.toString(s.add("a")));  // 3

io::println(Integer.toString(s.count("a")));   // 3
io::println(Integer.toString(s.distinct()));   // 2
io::println(Integer.toString(s.total()));      // 4
io::println(s.mostCommon());                   // a

s.remove("a");
io::println(Integer.toString(s.count("a")));   // 2
```

## Notes

- Removing the last occurrence of a value drops it from the distinct ordering.
- `mostCommon` scans the distinct values, so it is O(distinct).
