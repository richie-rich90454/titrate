# Boolean

Helpers for the `bool` type.

```titrate
import tt::lang::Boolean;
```

## API

| Signature | Description |
|---|---|
| `toString(value: bool): string` | `"true"` or `"false"`. |
| `parseBoolean(s: string): bool` | True only for the exact string `"true"`. |
| `logicalAnd(a: bool, b: bool): bool` | `a && b`. |
| `logicalOr(a: bool, b: bool): bool` | `a || b`. |
| `logicalNot(a: bool): bool` | `!a`. |

## Example

```titrate
import tt::lang::Boolean;

io::println(Boolean.toString(true));                              // true
io::println(Boolean.toString(Boolean.parseBoolean("true")));      // true
io::println(Boolean.toString(Boolean.parseBoolean("TRUE")));      // false
io::println(Boolean.toString(Boolean.logicalAnd(true, false)));   // false
```

## Notes

- `parseBoolean` is case-sensitive and treats everything except `"true"` as false (including `""` and `"1"`).
- The logical helpers are thin wrappers over the built-in operators.
