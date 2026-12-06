# checksum

The `tt.encoding.Checksum` module provides pure byte-oriented checksum routines. Inputs are `ArrayList<int>` of byte values, so every byte is preserved exactly.

```titrate
import tt.encoding.Checksum;
```

## API

| Signature | Description |
|-----------|-------------|
| `adler32(bytes: ArrayList<int>): long` | Adler-32 checksum. |
| `fletcher16(bytes: ArrayList<int>): int` | Fletcher-16 (modulo 255). |
| `fletcher32(bytes: ArrayList<int>): long` | Fletcher-32 (modulo 65535). |
| `crc16Ccitt(bytes: ArrayList<int>): int` | CRC-16/CCITT-FALSE (poly `0x1021`, init `0xFFFF`). |
| `crc32(bytes: ArrayList<int>): long` | CRC-32/ISO-HDLC (reflected `0xEDB88320`). |
| `xorChecksum(bytes: ArrayList<int>): int` | XOR of all byte values. |
| `byteSum(bytes: ArrayList<int>): int` | Plain sum of all byte values. |

## Example

```titrate
import tt.encoding.Checksum;
import tt.util.ArrayList;

let abc = new ArrayList<int>();
abc.add(97); abc.add(98); abc.add(99);

io::println(Long.toString(Checksum.adler32(abc)));  // 38600999
io::println(Long.toString(Checksum.crc32(abc)));
io::println(Integer.toString(Checksum.fletcher16(abc))); // 19495
```

## Notes

- Each function masks input bytes with `& 255`, so values outside 0-255 are truncated to a byte.
- Empty input yields the standard seeds: `adler32` = 1, `crc16Ccitt` = 65535, `crc32` = 0, others 0.
- The `long` results of `adler32`, `fletcher32` and `crc32` are unsigned 32-bit values held in a signed 64-bit type.
