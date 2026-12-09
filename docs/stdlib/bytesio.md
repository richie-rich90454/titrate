# BytesIO

In-memory binary stream with a read/write cursor.

```titrate
import tt::io::BytesIO;
```

## API

| Signature | Description |
|---|---|
| `BytesIO.init()` | Create an empty stream at position 0. |
| `initWithData(data: string)` | Load a string into the buffer and reset the position. |
| `read(count: int): string` | Read up to `count` bytes from the current position. |
| `readAll(): string` | Read everything from the current position. |
| `write(data: string): void` | Overwrite at the position, appending past the end. |
| `seek(position: int): int` | Move the cursor, clamped to `0..size()`; returns it. |
| `tell(): int` | Current position. |
| `size(): int` | Total buffer size. |
| `truncate(size: int): void` | Cut to `size` bytes, or to the current position when `size` is -1. |
| `toString(): string` | Entire buffer contents. |
| `reset(): void` | Move the cursor to 0. |
| `clear(): void` | Empty the buffer and reset the cursor. |
| `close(): void` | No-op. |
| `flush(): void` | No-op. |

## Example

```titrate
import tt::io::BytesIO;

let b: BytesIO = new BytesIO();
b.write("abc");
b.seek(1);
io::println(b.read(2));                 // bc
b.truncate(1);
io::println(b.toString());             // a
io::println(Integer.toString(b.tell())); // 1
```

## Notes

- Data is stored one character per buffer slot, so this is a string-backed stream rather than a true byte array.
- `write` overwrites from the current position or appends past the end.
- `seek` clamps to `0..size()`.
- `truncate(-1)` truncates at the current position.
- `close()` and `flush()` are no-ops.
- `initWithData(data)` is called on an existing instance; the constructor takes no arguments.
