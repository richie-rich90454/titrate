# base32

The `tt.encoding.Base32` module is a pure-Titrate Base32 (RFC 4648) codec. Strings are converted to UTF-8 bytes and back inside the module.

```titrate
import tt::encoding::Base32;
```

## API

| Signature | Description |
|---|---|
| `encodeBytes(bytes: ArrayList<int>): string` | Encode raw bytes with the RFC 4648 alphabet and `=` padding. |
| `decodeToBytes(data: string): ArrayList<int>` | Decode to bytes; an invalid character yields an empty list. |
| `isValid(data: string): bool` | True for canonical padded form: length multiple of 8, padding only at the end. |
| `encode(s: string): string` | UTF-8 encode a string to Base32. |
| `decode(s: string): string` | Decode Base32 back to a UTF-8 string. |

## Example

```titrate
io::println(encode("foo"));       // MZXW6===
io::println(decode("MZXW6==="));  // foo
io::println(encode("foobar"));    // MZXW6YTBOI======
io::println(Boolean.toString(isValid("MZXW6===")));  // true
io::println(Boolean.toString(isValid("MZXW6==")));   // false, bad length
```

## Notes

- Decoding is case-insensitive; output uses the uppercase alphabet.
- Invalid characters make `decodeToBytes` return an empty list, and `decode` then returns `""`.
- The codec operates on UTF-8 bytes internally, so non-ASCII strings round-trip.
