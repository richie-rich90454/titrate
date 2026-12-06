# BufferReader

Buffered reader over an in-memory string: characters, blocks, lines, peek and eof.

```titrate
import tt::io::BufferReader;
```

## API

| Signature | Description |
|---|---|
| `BufferReader.init(source: string)` | Read from the given string. |
| `readChar(): string` | Next character, or `""` at end of input. |
| `read(count: int): string` | Up to `count` characters, fewer at end of input. |
| `readLine(): string` | Next line, stripping `\r\n`, `\r` or `\n`. |
| `peek(): string` | Next character without consuming it, or `""` at end. |
| `eof(): bool` | True when the input is exhausted. |
| `pos(): int` | Current offset. |

## Example

```titrate
import tt::io::BufferReader;

let r: BufferReader = new BufferReader("ab\r\ncd\nef");
io::println(r.readLine());   // ab
io::println(r.readLine());   // cd
io::println(r.readLine());   // ef
io::println(Boolean.toString(r.eof())); // true
```

## Notes

- `readChar` and `peek` are O(1); `read` and `readLine` are O(n) in the number of characters returned.
- `read(count)` with `count <= 0` returns `""` and consumes nothing.
- `readLine` consumes the line terminator and returns an empty string for a blank line.
- `pos()` reflects consumed characters only.
