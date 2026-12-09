# ByteSize

Human-readable byte sizes and parsing back.

```titrate
import tt::math::ByteSize;
```

## API

| Signature | Description |
|---|---|
| `format(bytes: int): string` | Format a count like `"1.5 MiB"`. |
| `parse(text: string): int` | Parse `"512 B"`, `"1 KiB"`, `"1.5 MiB"`, `"2 MB"`, ...; throws on bad input. |

## Example

```titrate
import tt::math::ByteSize;

io::println(ByteSize.format(1536));                        // 1.5 KiB
io::println(Integer.toString(ByteSize.parse("1.5 MiB")));  // 1572864
```

## Notes

- Formatting uses binary units (1024-based), at most one fractional digit, dropped when zero.
- Units are capped at GiB.
- `parse` is case-insensitive for units and accepts both `KB`/`KiB` style spellings; it throws for an empty string or an unknown unit.
- Parsing rounds half away from zero.
- Negative values are formatted with a leading `-`.
