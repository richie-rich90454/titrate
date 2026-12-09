# hexdump

The `tt.encoding.Hexdump` module renders byte lists as canonical hex-dump lines and parses them back. It is pure Titrate with no native calls.

```titrate
import tt.encoding.Hexdump;
```

## API

| Signature | Description |
|-----------|-------------|
| `Hexdump.format(bytes: ArrayList<int>): string` | Render as offset / hex / ascii lines, 16 bytes per line. |
| `Hexdump.parse(text: string): ArrayList<int>` | Parse canonical hex-dump lines back into bytes. |

## Example

```titrate
import tt.encoding.Hexdump;
import tt.util.ArrayList;

let bytes = new ArrayList<int>();
bytes.add(72); bytes.add(101); bytes.add(108); bytes.add(108); bytes.add(111);
io::println(Hexdump.format(bytes));
// 00000000  48 65 6c 6c 6f                                    |Hello|

let parsed = Hexdump.parse("00000000  48 65");
io::println(Integer.toString(parsed.size()));  // 2
```

## Notes

- Each line is `offset  hex bytes  |ascii|`, with a gap after eight bytes.
- `parse` ignores the ascii column and any token that is not a valid two-character hex pair.
- Non-printable bytes render as `.` in the ascii column.
- `format` returns `""` for an empty byte list.
