# CharArray

A mutable fixed-size array of single-character strings. New arrays are filled with spaces; `fill` overwrites every slot and `toString` concatenates the contents.

```titrate
import tt::datastruct::CharArray;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init(size: int)` | Allocate `size` slots, each `" "`; negatives clamp to 0. |
| `get` | `get(index: int): string` | Read a slot. |
| `set` | `set(index: int, value: string): void` | Write a slot. |
| `fill` | `fill(value: string): void` | Set every slot to a value. |
| `size` | `size(): int` | Number of slots. |
| `toString` | `toString(): string` | Concatenate all slots. |

## Example

```titrate
let chars: CharArray = new CharArray(3);
io::println(chars.toString()); // "   " (three spaces)

chars.set(0, "a");
chars.set(1, "b");
chars.set(2, "c");
io::println(chars.toString()); // abc

chars.fill("x");
io::println(chars.toString()); // xxx
```

## Notes

- The size is fixed at construction; there is no append or resize.
- `set` accepts any string, not only a single character, despite the name.
- `get`/`set` use raw list indexing and will fail for out-of-range indices.
