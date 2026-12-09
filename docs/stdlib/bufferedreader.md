# BufferedReader

Line-oriented buffered reader over a file, implementing `Reader`.

```titrate
import tt::io::BufferedReader;
```

## API

| Signature | Description |
|---|---|
| `BufferedReader.init(path: string)` | Open a file. |
| `read(): string` | Next line, or `null` at end of file. |
| `readLine(): string` | Next line, or `null` at end of file (same as `read`). |
| `readAll(): string` | All remaining lines joined with `\n`. |
| `lines(): ArrayList<string>` | All remaining lines. |
| `peek(): string` | Next line without consuming it. |
| `readChar(): string` | Next character, or `null` at end of stream. |
| `mark(): void` | Remember the current line position. |
| `reset(): void` | Return to the marked line position. |
| `skip(n: int): int` | Skip up to `n` lines; returns how many were skipped. |
| `close(): void` | Close the underlying file (idempotent). |
| `open(path: string): BufferedReader` | Convenience constructor. |

## Example

```titrate
import tt::io::BufferedReader;

let r: BufferedReader = open("data.txt");
let line: string = r.readLine();
while (line != null) {
    io::println(line);
    line = r.readLine();
}
r.close();
```

## Notes

- `read` and `readLine` are equivalent; both return `null` at end of file.
- `readChar` caches the whole file on first use and is independent of the line buffer position.
- `mark`/`reset` only rewind the line buffer.
- `readAll` and `lines` append a newline after every line, including the last.
- `skip` returns the number of lines actually skipped.
