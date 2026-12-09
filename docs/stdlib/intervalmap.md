# intervalmap

The `tt.datastruct.IntervalMap` module provides `IntervalMap<V>`, a map keyed by integer intervals that answers point lookups directly.

```titrate
import tt::datastruct::IntervalMap;
```

## API

| Signature | Description |
|---|---|
| `fn init()` | Create an empty interval map. |
| `put(start: int, end: int, value: V): void` | Map the half-open interval `[start, end)` to `value`, removing every overlapping interval first. |
| `get(point: int): V` | Value of the interval containing `point`, or `null`. |
| `size(): int` | Number of stored intervals. |
| `clear(): void` | Remove all intervals. |

## Example

```titrate
let m: IntervalMap<string> = new IntervalMap<string>();
m.put(0, 10, "a");
m.put(20, 30, "b");
m.put(5, 7, "c");  // removes [0,10), which overlapped

io::println(m.get(6));   // c
io::println(m.get(9));   // null, old interval was dropped
io::println(m.get(20));  // b
io::println(m.get(30));  // null, end is exclusive
io::println(Integer.toString(m.size()));  // 2
```

## Notes

- Intervals are half-open: `start` is included, `end` is not.
- `put` removes every overlapping interval rather than merging values.
- A `put` with `start >= end` is ignored.
