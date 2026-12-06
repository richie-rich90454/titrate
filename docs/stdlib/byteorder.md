# ByteOrder

Big- and little-endian integer encoding over byte lists.

```titrate
import tt::io::ByteOrder;
```

## API

| Signature | Description |
|---|---|
| `encodeBigEndian(value: long, byteCount: int): ArrayList<int>` | Encode, most-significant byte first. |
| `decodeBigEndian(bytes: ArrayList<int>): long` | Interpret bytes as a big-endian integer. |
| `encodeLittleEndian(value: long, byteCount: int): ArrayList<int>` | Encode, least-significant byte first. |
| `decodeLittleEndian(bytes: ArrayList<int>): long` | Interpret bytes as a little-endian integer. |

## Example

```titrate
import tt::io::ByteOrder;
import tt::util::ArrayList;

let big: ArrayList<int> = encodeBigEndian(0x01020304, 4);
io::println(Integer.toString(big.get(0)));   // 1
io::println(Integer.toString(big.get(3)));   // 4
io::println(Boolean.toString(decodeBigEndian(big) == 0x01020304));  // true

let little: ArrayList<int> = encodeLittleEndian(0x01020304, 4);
io::println(Integer.toString(little.get(0)));   // 4
```

## Notes

- Byte elements are masked with `0xFF` when decoding.
- Encoding keeps the low `byteCount` bytes; higher bits are discarded.
- Decoding accumulates every element, so more than 8 bytes can overflow a `long`.
- Empty input decodes to 0.
