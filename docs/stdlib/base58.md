# base58

The `tt.encoding.Base58` module is a pure-Titrate Base58 codec using the Bitcoin alphabet. Byte lists are treated as big integers in base 256 during conversion.

```titrate
import tt::encoding::Base58;
```

## API

| Signature | Description |
|---|---|
| `encodeBytes(bytes: ArrayList<int>): string` | Encode raw bytes; leading zero bytes become leading `1` characters. |
| `decodeToBytes(data: string): ArrayList<int>` | Decode to bytes; an invalid character yields an empty list. |
| `isValid(data: string): bool` | True when every character is in the alphabet (empty is valid). |
| `encode(s: string): string` | UTF-8 encode a string to Base58. |
| `decode(s: string): string` | Decode Base58 back to a UTF-8 string. |

## Example

```titrate
io::println(encode("hello world"));       // StV1DL6CwTryKyV
io::println(decode("StV1DL6CwTryKyV"));   // hello world
io::println(Boolean.toString(isValid("0")));  // false, 0 is not in the alphabet
io::println(Boolean.toString(isValid("123"))); // true
```

## Notes

- The alphabet omits `0`, `O`, `I`, and `l` to avoid visual ambiguity.
- Leading `1` characters decode back to leading zero bytes, preserving round-trips.
- Invalid characters make `decodeToBytes` return an empty list.
