# BitString

A compact bit string backed by 64-bit words. Index 0 is the leftmost character of the binary representation. It can render itself to a `0`/`1` string and reload from one, resizing as needed.

```titrate
import tt::datastruct::BitString;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(size: int)` | Allocate `size` bits; negatives clamp to 0. |
| `size` | `size(): int` | Number of bits. |
| `set` | `set(index: int): void` | Set a bit; out-of-range ignored. |
| `clear` | `clear(index: int): void` | Clear a bit; out-of-range ignored. |
| `test` | `test(index: int): bool` | Read a bit; false when out of range. |
| `toBinaryString` | `toBinaryString(): string` | Render as a string of `0`/`1`. |
| `fromBinaryString` | `fromBinaryString(bits: string): void` | Replace contents from a `0`/`1` string and resize. |

## Example

```titrate
let bits: BitString = new BitString(8);
bits.set(0);
bits.set(2);
bits.set(7);

io::println(bits.toBinaryString()); // 10100001
bits.clear(2);
io::println(bits.toBinaryString()); // 10000001

bits.fromBinaryString("10110");
io::println(Integer.toString(bits.size())); // 5
```

## Notes

- Only the characters `"1"` are treated as set in `fromBinaryString`; anything else is a zero bit.
- Out-of-range writes are ignored and reads return `false`.
- `fromBinaryString` replaces the current contents entirely.
