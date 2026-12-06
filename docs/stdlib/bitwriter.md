# BitWriter

MSB-first bit packing into bytes.

```titrate
import tt::encoding::BitWriter;
```

## API

| Signature | Description |
|---|---|
| `BitWriter.init()` | Create an empty writer. |
| `writeBit(bit: int): void` | Append one bit (only the low bit is used). |
| `writeBits(value: int, count: int): void` | Append the low `count` bits of `value`, most significant first. |
| `toBytes(): ArrayList<int>` | Flush the partial byte zero-padded and return all bytes. |

## Example

```titrate
import tt::encoding::BitWriter;
import tt::util::ArrayList;

let w: BitWriter = new BitWriter();
w.writeBits(0b1010101010101, 13);
let bytes: ArrayList<int> = w.toBytes();
io::println(Integer.toString(bytes.get(0)));   // 170
io::println(Integer.toString(bytes.get(1)));   // 168
io::println(Integer.toString(bytes.size()));   // 2
```

## Notes

- Bits are emitted most-significant first.
- `writeBits(value, count)` emits exactly `count` bits; `count <= 0` writes nothing.
- `toBytes()` does not reset the writer, so it can be called repeatedly.
- The final partial byte is padded with zeros on the right.
