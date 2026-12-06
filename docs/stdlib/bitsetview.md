# BitsetView

A non-owning view over a contiguous range of a shared `BitVector`. Reads and writes go through the view to the underlying vector, so mutations are visible to every holder of the same `BitVector`. The view clamps its start and length to the vector's bounds at construction.

```titrate
import tt::datastruct::BitsetView;
import tt::util::BitVector;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(bits: BitVector, start: int, length: int)` | Create a view; negatives clamp to 0 and the range is truncated to the vector. |
| `size` | `size(): int` | Number of bits in the view. |
| `test` | `test(index: int): bool` | Read a bit relative to the view; false when out of range. |
| `set` | `set(index: int): void` | Set a bit. |
| `clear` | `clear(index: int): void` | Clear a bit. |
| `flip` | `flip(index: int): void` | Toggle a bit. |

## Example

```titrate
let bits: BitVector = new BitVector(16);
bits.set(2);
bits.set(5);

let v: BitsetView = new BitsetView(bits, 2, 6);
io::println(Integer.toString(v.size()));  // 6
io::println(Boolean.toString(v.test(0))); // true  (bits[2])
io::println(Boolean.toString(v.test(3))); // true  (bits[5])

v.flip(0);
io::println(Boolean.toString(bits.test(2))); // false
```

## Notes

- Out-of-view indices are silently ignored (writes) or read as `false`.
- The view holds a reference to the vector; the vector must outlive it.
- No bounds exception is thrown.
