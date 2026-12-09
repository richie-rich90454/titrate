# lazyseq

`tt.util.LazySeq` generates values on demand from a producer function and caches each value once computed.

```titrate
import tt.util.LazySeq;
```

## API

| Signature | Description |
|-----------|-------------|
| `new LazySeq(producer: fn(int): Variant)` | Build from an index-based producer. |
| `next(): Variant` | Next value (from cache or produced). |
| `reset(): void` | Rewind the cursor to the start. |
| `take(n: int): ArrayList<Variant>` | Reset, then collect the first `n` values. |

Module-level:

| Signature | Description |
|-----------|-------------|
| `lazySeq(producer: fn(int): Variant): LazySeq` | Create a sequence. |
| `rangeSeq(start: int, end: int): LazySeq` | Sequence over `start..` (the `end` argument is not applied by the producer). |

## Example

```titrate
import tt.util.LazySeq;

let seq = lazySeq(fn(i: int): Variant => i * i);
io::println(Integer.toString(seq.next() as int)); // 0
io::println(Integer.toString(seq.next() as int)); // 1
seq.reset();
let first4 = seq.take(4); // [0, 1, 4, 9]
```

## Notes

- The producer receives the current index and its result is cached by position.
- `take` calls `reset()` first, so the cursor is left after the taken values.
- `rangeSeq(start, end)` ignores `end`; it simply yields `start + i`. Use a producing closure if you need bounded output.
- `producer`, `index` and `cache` are public fields.
