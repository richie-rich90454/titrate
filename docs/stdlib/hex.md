# hex

The `tt.encoding.Hex` module converts between strings/byte lists and their hexadecimal representation.

```titrate
import tt.encoding.Hex;
```

## API

| Signature | Description |
|-----------|-------------|
| `Hex.encode(input: string): string` | Hex-encode a string (lowercase). |
| `Hex.decode(input: string): string` | Decode a hex string back to a string. |
| `Hex.encodeUpperCase(data: string): string` | Hex-encode then uppercase. |
| `Hex.encodeLowerCase(data: string): string` | Hex-encode then lowercase. |
| `Hex.encodeBytes(bytes: ArrayList<int>): string` | Encode byte values to hex. |
| `Hex.decodeToBytes(data: string): ArrayList<int>` | Decode hex to byte values. |

## Example

```titrate
import tt.encoding.Hex;
import tt.util.ArrayList;

let encoded = Hex.encode("AB");        // "4142"
let decoded = Hex.decode("4142");      // "AB"

let bytes = new ArrayList<int>();
bytes.add(0); bytes.add(15); bytes.add(255);
io::println(Hex.encodeBytes(bytes));   // "000fff"
let back = Hex.decodeToBytes("ab");    // [171]
```

## Notes

- `decode` and `decodeToBytes` stop at the last complete byte pair; a trailing odd character is ignored.
- `Hex._hexVal` returns `0` for invalid characters, so malformed input decodes silently rather than throwing.
- `encodeUpperCase`/`encodeLowerCase` reuse the native encode then re-case the result.
