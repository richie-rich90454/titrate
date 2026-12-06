# Byte

Helpers for the 8-bit `byte` type.

```titrate
import tt::lang::Byte;
```

## API

| Signature | Description |
|---|---|
| `parse(s: string): byte` | Parse a decimal string. |
| `toString(value: byte): string` | Decimal representation. |

## Example

```titrate
import tt::lang::Byte;

let b: byte = Byte.parse("42");
io::println(Byte.toString(b));   // 42
```

## Notes

- `parse` delegates to `Integer.parseInt`; malformed input throws.
- `byte` is an 8-bit signed integer, so values outside its range follow the language's narrowing rules.
- There is no radix or hex parsing here.
