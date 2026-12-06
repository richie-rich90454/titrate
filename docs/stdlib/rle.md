# rle

The `tt.encoding.Rle` module implements run-length encoding over byte lists as a pure-Titrate codec. Each run is stored as two characters: the byte value and a count from 1 to 255.

```titrate
import tt::encoding::Rle;
```

## API

| Signature | Description |
|---|---|
| `encode(values: ArrayList<int>): string` | Encode a byte list into value/count pairs. |
| `decode(data: string): ArrayList<int>` | Decode a byte-string encoding; invalid input yields an empty list. |
| `isValid(data: string): bool` | True when every pair has a byte value 0..255 and a count 1..255. |

## Example

```titrate
let values: ArrayList<int> = new ArrayList<int>();
values.add(1); values.add(1); values.add(1); values.add(2);

let encoded: string = encode(values);
let back: ArrayList<int> = decode(encoded);
io::println(Integer.toString(back.size()));  // 4
io::println(Boolean.toString(isValid(encoded)));  // true
```

## Notes

- Runs longer than 255 are split into several pairs.
- The encoded form is a binary string of raw character codes, not printable text.
- Odd-length input or a zero count makes `decode` return an empty list and `isValid` false.
