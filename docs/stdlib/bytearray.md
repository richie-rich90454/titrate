# ByteArray

A mutable sequence of `byte` values. `toHex()` renders each byte as exactly two lowercase hex digits (values masked to `0xFF`, so signed bytes work too), and `equals` compares contents element by element.

```titrate
import tt::datastruct::ByteArray;
```

## API

| Method | Signature | Description |
|---|---|---|
| `init` | `init()` | Create an empty array. |
| `set` | `set(index: int, value: byte): void` | Replace a byte. |
| `get` | `get(index: int): byte` | Read a byte. |
| `append` | `append(value: byte): void` | Append a byte. |
| `extend` | `extend(other: ByteArray): void` | Append all bytes of another array. |
| `size` | `size(): int` | Number of bytes. |
| `toHex` | `toHex(): string` | Lowercase hex rendering. |
| `toString` | `toString(): string` | Render as `[65, 66, 67]`. |
| `equals` | `equals(other: ByteArray): bool` | Content equality. |

## Example

```titrate
let bytes: ByteArray = new ByteArray();
bytes.append(65 as byte);
bytes.append(66 as byte);
bytes.append(67 as byte);

io::println(bytes.toHex());    // 414243
io::println(bytes.toString()); // [65, 66, 67]

bytes.set(1, 88 as byte);
io::println(bytes.toString()); // [65, 88, 67]
```

## Notes

- `get`/`set` use the underlying list indexing and will fail for out-of-range indices.
- `toHex` masks each byte to 8 bits, so negative (signed) byte values render correctly.
- There is no `remove` or `slice`.
