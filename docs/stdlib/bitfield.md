# BitField

Multi-bit field extraction, insertion, and two's-complement sign extension for
packed integer layouts. The companion `tt::math::Bit` module covers single-bit
and population-count operations.

```titrate
import tt::util::BitField;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `bitMask` | `bitMask(width: int): int` | Low `width` bits set; -1 for width >= 32 |
| `extractBits` | `extractBits(value: int, lsb: int, width: int): int` | Extract `width` bits at `lsb` |
| `insertBits` | `insertBits(value: int, lsb: int, width: int, field: int): int` | Replace `width` bits at `lsb` |
| `signExtend` | `signExtend(value: int, width: int): int` | Interpret low bits as signed |
| `isBitSet` | `isBitSet(value: int, position: int): bool` | Test one bit |

## Example

```titrate
import tt::util::BitField;

io::println(Integer.toString(BitField.bitMask(4)));        // 15
io::println(Integer.toString(BitField.extractBits(0xAB, 4, 4))); // 10
io::println(Integer.toString(BitField.insertBits(0, 4, 4, 10))); // 160
io::println(Integer.toString(BitField.signExtend(0x8, 4)));      // -8
io::println(Boolean.toString(BitField.isBitSet(4, 2)));          // true
```

## Notes

- `bitMask(width)` returns 0 for non-positive widths and -1 once `width >= 32`,
  reflecting the 32-bit `int`.
- `insertBits` preserves bits outside the target field.
- `signExtend(value, width)` treats bit `width - 1` as the sign bit and fills
  the higher bits with ones when it is set.
- `isBitSet` shifts by `position`; positions outside `0..31` are not guarded.
