# BitReader

MSB-first bit reader over a byte list.

```titrate
import tt::encoding::BitReader;
```

## API

| Signature | Description |
|---|---|
| `BitReader.init(data: ArrayList<int>)` | Read bits from the given bytes. |
| `readBit(): int` | Next bit (0 or 1), or -1 when exhausted. |
| `readBits(count: int): int` | Read `count` bits as an int, or -1 if too few remain. |
| `remaining(): int` | Bits not yet consumed. |

## Example

```titrate
import tt::encoding::BitReader;
import tt::util::ArrayList;

let bytes: ArrayList<int> = new ArrayList<int>();
bytes.add(170);   // 10101010

let r: BitReader = new BitReader(bytes);
io::println(Integer.toString(r.readBits(4)));   // 10
io::println(Integer.toString(r.readBit()));    // 1
io::println(Integer.toString(r.remaining()));  // 3
```

## Notes

- Bits are consumed most-significant first.
- `readBit()` returns -1 when exhausted; `readBits()` returns -1 when fewer than `count` bits remain.
- `readBits(0)` returns 0 and consumes nothing.
- Byte values are masked with `& 255`.
