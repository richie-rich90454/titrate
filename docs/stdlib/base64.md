# Base64

Base64 and related text encodings. The `Base64` class handles standard and
URL-safe Base64 plus raw byte arrays; top-level functions add Base32, Base16,
and Base85 (Ascii85).

```titrate
import tt::encoding::Base64;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `Base64` | `encode` | `encode(input: string): string` | Standard Base64 with padding |
| `Base64` | `decode` | `decode(input: string): string` | Decode; returns `""` on error |
| `Base64` | `encodeUrlSafe` | `encodeUrlSafe(data: string): string` | URL-safe alphabet, no padding |
| `Base64` | `decodeUrlSafe` | `decodeUrlSafe(data: string): string` | Decode URL-safe input |
| `Base64` | `encodeWithoutPadding` | `encodeWithoutPadding(data: string): string` | Standard alphabet, padding stripped |
| `Base64` | `encodeBytes` | `encodeBytes(bytes: ArrayList<int>): string` | Encode raw bytes |
| `Base64` | `decodeToBytes` | `decodeToBytes(data: string): ArrayList<int>` | Decode to raw bytes |
| top-level | `encodeBase32` | `encodeBase32(s: string): string` | Base32 (RFC 4648) |
| top-level | `decodeBase32` | `decodeBase32(s: string): string` | Base32 decode |
| top-level | `encodeBase16` | `encodeBase16(s: string): string` | Hex encode |
| top-level | `decodeBase16` | `decodeBase16(s: string): string` | Hex decode |
| top-level | `encodeBase85` | `encodeBase85(s: string): string` | Ascii85 encode |
| top-level | `decodeBase85` | `decodeBase85(s: string): string` | Ascii85 decode |

## Example

```titrate
import tt::encoding::Base64;

let enc = Base64.encode("hello");
io::println(enc);                        // aGVsbG8=
io::println(Base64.decode(enc));          // hello

let url = Base64.encodeUrlSafe("hi?");
io::println(Base64.decodeUrlSafe(url));   // hi?

io::println(Base64.encodeBase16("A"));    // 41
io::println(Base64.decodeBase32(Base64.encodeBase32("data"))); // data
```

## Notes

- `decode` and `decodeUrlSafe` swallow malformed input and return `""` rather
  than throwing.
- `encodeUrlSafe` uses `-`/`_` and omits `=` padding; `decodeUrlSafe` restores
  padding before decoding.
- The alphabets are loaded from `encoding/base64_alphabets.json` when
  available, falling back to the standard RFC 4648 alphabets.
- `encodeBase16` operates on UTF-16 code units of the string, not UTF-8 bytes;
  Base32/Base85 use UTF-8 byte encoding.
