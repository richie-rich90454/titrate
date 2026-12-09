# ResourceLimits

Soft and hard limits for a resource. The soft limit is the advisory ceiling; the hard limit is the absolute ceiling. This is plain data with formatting, clamping, and exceeded checks.

```titrate
import tt::platform::ResourceLimits;
```

## API

| Method | Signature | Description |
|--------|-----------|-------------|
| `ResourceLimits.init` | `init(soft: long, hard: long)` | Set both limits |
| `ResourceLimits.isValid` | `isValid(): bool` | Both non-negative and `soft <= hard` |
| `ResourceLimits.clamp` | `clamp(value: long): long` | Clamp into `[0, hard]` |
| `ResourceLimits.exceededSoft` | `exceededSoft(value: long): bool` | `value > soft` |
| `ResourceLimits.exceededHard` | `exceededHard(value: long): bool` | `value > hard` |
| `ResourceLimits.exceeded` | `exceeded(value: long): bool` | Same as `exceededHard` |
| `ResourceLimits.format` | `format(): string` | `"soft=<n>, hard=<n>"` |

Public fields: `soft: long`, `hard: long`.

## Example

```titrate
let limits: ResourceLimits = new ResourceLimits(10L, 20L);
io::println(Boolean.toString(limits.isValid()));   // true
io::println(Long.toString(limits.clamp(50L)));     // 20
io::println(Boolean.toString(limits.exceededSoft(15L))); // true
io::println(Boolean.toString(limits.exceeded(21L))); // true
io::println(limits.format());                      // "soft=10, hard=20"
```

## Notes

- Use `long` literals (`10L`) for the constructor arguments.
- A negative request clamps to `0`.
- `exceeded` and `exceededHard` are the same check; `exceeded` is the one that must block.
