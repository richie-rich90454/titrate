# UuidExt

Formats and inspects UUID strings without native calls. Accepts canonical, braced (`{...}`), `urn:uuid:`, or bare-hex input.

```titrate
import tt::uuid::UuidExt;
```

## API

| Member | Signature | Description |
|--------|-----------|-------------|
| `UuidExt.init` | `init(input: string)` | Parse a UUID in any accepted form |
| `UuidExt.toString` | `toString(): string` | Canonical dashed form |
| `normalize` | `normalize(input: string): string` | 32 lowercase hex chars, or `""` if unparseable |
| `format` | `format(hex32: string): string` | Dash 32 hex chars as 8-4-4-4-12, or `""` |
| `isValid` | `isValid(input: string): bool` | Whether the input normalizes to 32 hex chars |

Public fields: `valid: bool`, `hex: string`, `canonical: string`, `version: int`, `variant: int`, `variantName: string`.

## Example

```titrate
let u: UuidExt = new UuidExt("550e8400-e29b-41d4-a716-446655440000");
io::println(Integer.toString(u.version)); // 4
io::println(Integer.toString(u.variant)); // 1
io::println(u.variantName);               // "RFC4122"
io::println(u.canonical);                 // "550e8400-e29b-41d4-a716-446655440000"
```

## Notes

- `variantName` is one of `"NCS"`, `"RFC4122"`, `"Microsoft"`, `"Future"`, or `"invalid"`.
- Invalid input leaves `canonical` as `""`, `version` as `0`, and `variant` as `-1`.
- `null` normalizes to `""`.
