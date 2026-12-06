# AsyncFile

Callback-based file I/O. `AsyncFileReader` streams a file in chunks and
`AsyncFileWriter` buffers writes until flushed. Operations are synchronous under
the hood but expose callback APIs.

```titrate
import tt::io::AsyncFile;
```

## API

| Type | Member | Signature | Description |
|------|--------|-----------|-------------|
| `AsyncFileReader` | `init` | `init(path: string, bufferSize: int)` | Open a reader over a file |
| `AsyncFileReader` | `readAll` | `readAll(callback: fn(string): void): void` | Stream every chunk |
| `AsyncFileReader` | `readChunk` | `readChunk(offset: long, length: int, callback: fn(string): void): void` | Read a specific range |
| `AsyncFileReader` | `readLines` | `readLines(callback: fn(string): void, onComplete: fn(): void): void` | Stream lines |
| `AsyncFileReader` | `getProgress` | `getProgress(): double` | Fraction read, 0.0 to 1.0 |
| `AsyncFileReader` | `getPosition` | `getPosition(): long` | Current byte offset |
| `AsyncFileReader` | `isEof` | `isEof(): bool` | End of file reached |
| `AsyncFileReader` | `getPath` | `getPath(): string` | File path |
| `AsyncFileReader` | `getBufferSize` | `getBufferSize(): int` | Chunk size |
| `AsyncFileReader` | `reset` | `reset(): void` | Rewind to the start |
| `AsyncFileWriter` | `init` | `init(path: string)` | Open a writer for a path |
| `AsyncFileWriter` | `write` | `write(data: string): void` | Buffer text |
| `AsyncFileWriter` | `writeLine` | `writeLine(data: string): void` | Buffer a line with `\n` |
| `AsyncFileWriter` | `flush` | `flush(callback: fn(): void): void` | Append buffered text to the file |
| `AsyncFileWriter` | `close` | `close(): void` | Flush and finish |
| `AsyncFileWriter` | `getPath` | `getPath(): string` | File path |
| `AsyncFileWriter` | `bufferedChunks` | `bufferedChunks(): int` | Pending chunks |
| `AsyncFileWriter` | `isFlushing` | `isFlushing(): bool` | Flush in progress |
| top-level | `readWithProgress` | `readWithProgress(path: string, bufferSize: int, onChunk: fn(string): void, onProgress: fn(double): void): void` | Stream with progress callbacks |

## Example

```titrate
import tt::io::AsyncFile;

let reader = new AsyncFileReader("data.txt", 4096);
reader.readLines(fn(line: string): void {
    io::println(line);
}, fn(): void {
    io::println("done");
});

let writer = new AsyncFileWriter("out.txt");
writer.writeLine("hello");
writer.close();
```

## Notes

- `readLines` emits a final partial line if the file does not end with `\n`,
  then calls `onComplete`.
- `getProgress` returns 0.0 for an empty or unknown-size file and 1.0 once the
  position reaches the file size.
- `AsyncFileWriter.flush` appends to the file; it does not truncate existing
  content. `close` flushes without a callback.
- `readWithProgress` reads chunks directly and reports progress after each
  chunk; callbacks run on the calling thread.
