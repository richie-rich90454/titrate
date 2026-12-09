# varint

The `tt.encoding.Varint` module implements LEB128 variable-length integers in pure Titrate. Encoded values are byte strings: one character per byte, each with a value 0..255.

```titrate
import tt::encoding::Varint;
```

## API

| Signature | Description |
|---|---|
| `encode(value: int): string` | Encode one non-negative int; negative values yield `""`. |
| `decode(data: string): int` | Decode one value; returns `-1` for empty, truncated, or out-of-range input. |
| `encodeList(values: ArrayList<int>): string` | Encode a list; `""` if any value is negative. |
| `decodeList(data: string): ArrayList<int>` | Decode a concatenated list; an invalid tail yields an empty list. |
| `isValid(data: string): bool` | True when every encoded value decodes successfully. |

## Example

```titrate
let encoded: string = encode(300);
io::println(Integer.toString(decode(encoded)));  // 300

let values: ArrayList<int> = new ArrayList<int>();
values.add(0); values.add(127); values.add(128); values.add(300);
let packed: string = encodeList(values);
let back: ArrayList<int> = decodeList(packed);
io::println(Integer.toString(back.size()));  // 4
io::println(Boolean.toString(isValid(packed)));  // true
```

## Notes

- Only non-negative ints are supported; there is no zigzag encoding for negatives.
- `decode` accepts at most 5 bytes and rejects values above 2147483647, returning `-1`.
- The output is a binary string of raw character codes, not printable text.
