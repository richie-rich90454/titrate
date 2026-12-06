# BitSet

A compact, fixed-capacity array of bits backed by 64-bit words. Indices outside `[0, size)` are ignored on writes and read as `false`. Supports the usual set algebra (`and`, `or`, `xor`, `andNot`), population counting, and range operations.

```titrate
import tt::util::BitSet;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(n: int)` | Allocate a set with capacity `n` bits. |
| `set` | `set(bit: int): void` | Set a bit. |
| `clear` | `clear(bit: int): void` | Clear a bit. |
| `get` | `get(bit: int): bool` | Read a bit. |
| `flip` | `flip(bit: int): void` | Toggle a bit. |
| `and` | `and(other: BitSet): BitSet` | Bitwise AND with another set. |
| `and` | `and(a: BitSet, b: BitSet): BitSet` | Overload: AND of two sets. |
| `or` | `or(other: BitSet): BitSet` | Bitwise OR. |
| `xor` | `xor(other: BitSet): BitSet` | Bitwise XOR. |
| `andNot` | `andNot(other: BitSet): BitSet` | Bits set here but not in `other`. |
| `cardinality` | `cardinality(): int` | Number of set bits. |
| `nextSetBit` | `nextSetBit(from: int): int` | First set bit at or after `from`, or -1. |
| `nextClearBit` | `nextClearBit(from: int): int` | First clear bit at or after `from`, or `size`. |
| `isEmpty` | `isEmpty(): bool` | True when no bit is set. |
| `size` | `size(): int` | Capacity in bits. |
| `length` | `length(): int` | Index of the highest set bit plus one. |
| `clearAll` | `clearAll(): void` | Clear every bit. |
| `setRange` | `setRange(from: int, to: int): void` | Set bits in the inclusive range. |
| `clearRange` | `clearRange(from: int, to: int): void` | Clear bits in the inclusive range. |
| `flipRange` | `flipRange(from: int, to: int): void` | Flip bits in the inclusive range. |
| `clone` | `clone(): BitSet` | Copy of this set. |
| `toString` | `toString(): string` | Render as `{1, 3, 5}`. |
| `intersects` | `intersects(other: BitSet): bool` | True if any bit is set in both. |

## Example

```titrate
let b: BitSet = new BitSet(16);
b.set(1);
b.set(3);
b.set(5);

io::println(Integer.toString(b.cardinality())); // 3
io::println(Integer.toString(b.nextSetBit(2))); // 3
io::println(b.toString());                      // {1, 3, 5}

let c: BitSet = b.clone();
c.clear(3);
io::println(Integer.toString(b.and(c).cardinality())); // 2
```

## Notes

- Capacity is fixed at construction; there is no `add`/growth.
- Set operations iterate over the shorter of the two word arrays, so results are sized to the receiver.
- `words` and `size` are public fields.
