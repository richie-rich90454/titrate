# BitVector

A fixed-width compact bit vector backed by `BitSet`. Indices outside `[0, size)` are ignored on writes and read as `false`. Supports bitwise combination with other vectors of the same width.

```titrate
import tt::util::BitVector;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(size: int)` | Allocate `size` bits; negatives clamp to 0. |
| `set` | `set(index: int): void` | Set a bit. |
| `clear` | `clear(index: int): void` | Clear a bit. |
| `test` | `test(index: int): bool` | Read a bit. |
| `flip` | `flip(index: int): void` | Toggle a bit. |
| `and` | `and(other: BitVector): BitVector` | Bitwise AND. |
| `or` | `or(other: BitVector): BitVector` | Bitwise OR. |
| `xor` | `xor(other: BitVector): BitVector` | Bitwise XOR. |
| `cardinality` | `cardinality(): int` | Number of set bits. |
| `isEmpty` | `isEmpty(): bool` | True when no bit is set. |
| `clearAll` | `clearAll(): void` | Clear every bit. |
| `clone` | `clone(): BitVector` | Independent copy. |
| `toString` | `toString(): string` | Render as a set literal. |

## Example

```titrate
let a: BitVector = new BitVector(8);
let b: BitVector = new BitVector(8);
a.set(0); a.set(1); a.set(2);
b.set(2); b.set(3);

let both: BitVector = a.and(b);
let either: BitVector = a.or(b);

io::println(Integer.toString(both.cardinality()));   // 1
io::println(Integer.toString(either.cardinality())); // 4

a.flip(1);
io::println(Boolean.toString(a.test(1))); // false
```

## Notes

- `size` and `bits` are public fields.
- Results of `and`/`or`/`xor` are sized to the receiver.
- Out-of-range indices behave like `BitSet`: ignored on writes, `false` on reads.
