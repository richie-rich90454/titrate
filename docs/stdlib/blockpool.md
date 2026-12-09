# BlockPool

A fixed-size block allocator over a backing byte array. `acquire()` hands out the first free block index (or -1 when exhausted) and `release()` returns it to the pool, so blocks are reused.

```titrate
import tt::datastruct::BlockPool;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(blockSize: int, blocks: int)` | Reserve `blocks` blocks of `blockSize` bytes; invalid values clamp. |
| `blockSize` | `blockSize(): int` | Size of each block in bytes. |
| `available` | `available(): int` | Number of free blocks. |
| `bufferSize` | `bufferSize(): int` | Total backing bytes (`blockSize * blocks`). |
| `acquire` | `acquire(): int` | Take a free block index, or -1 if none. |
| `release` | `release(index: int): void` | Return a block; invalid or already-free indices are ignored. |

## Example

```titrate
let p: BlockPool = new BlockPool(8, 4);
io::println(Integer.toString(p.bufferSize())); // 32

let a: int = p.acquire(); // 0
let b: int = p.acquire(); // 1
p.release(a);
io::println(Integer.toString(p.acquire())); // 0 again
io::println(Integer.toString(p.available())); // 3
```

## Notes

- `acquire()` scans from index 0 each time and returns -1 when no block is free.
- `release()` ignores out-of-range indices and double releases.
- `blockSize` below 1 is clamped to 1; `blocks` below 0 is clamped to 0.
- The backing byte array is internal; there are no read/write accessors for block contents.
