# userstring

`tt.util.UserString` wraps a string so it is easy to subclass and customise string-like behaviour. It delegates to the `String` module.

```titrate
import tt.util.UserString;
```

## API

| Signature | Description |
|-----------|-------------|
| `new UserString()` | Wrap an empty string. |
| `initFromString(s: string)` | Set the wrapped string. |
| `length(): int` | Length. |
| `charAt(index: int): string` | Character at an index as a string. |
| `substring(start: int, end: int): string` | Substring `[start, end)`. |
| `indexOf(sub: string): int` | First index of `sub`, or `-1`. |
| `lastIndexOf(sub: string): int` | Last index of `sub`, or `-1`. |
| `contains(sub: string): bool` | Whether `sub` occurs. |
| `startsWith(prefix: string): bool` / `endsWith(suffix: string): bool` | Prefix/suffix checks. |
| `toUpperCase(): string` / `toLowerCase(): string` | Case copies. |
| `trim(): string` | Strip leading/trailing whitespace. |
| `replace(target: string, replacement: string): string` | Replace all occurrences. |
| `split(delim: string): ArrayList<string>` | Split by delimiter. |
| `count(sub: string): int` | Occurrences of `sub`. |
| `isEmpty(): bool` | Whether empty. |
| `toString(): string` | Underlying string. |

## Example

```titrate
import tt.util.UserString;

let us = new UserString();
us.initFromString("Hello, world");
io::println(Integer.toString(us.length())); // 12
io::println(us.toUpperCase());              // HELLO, WORLD
io::println(Integer.toString(us.count("o"))); // 2
```

## Notes

- `data` is a public field holding the wrapped string.
- Most methods return plain `string` values rather than a new `UserString`.
- The constructor is `init`; use `initFromString` to seed it.
