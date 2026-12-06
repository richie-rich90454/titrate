# pathutils

The `tt.os.PathUtils` module provides pure, lexical path manipulation with no filesystem access. Both `/` and `\` are accepted as separators and normalized to `/`.

```titrate
import tt::os.PathUtils;
```

## API

| Signature | Description |
|---|---|
| `normalize(path: string): string` | Collapse duplicate separators, drop `.`, resolve `..` lexically, preserve leading separator or drive prefix. |
| `join(parts: ArrayList<string>): string` | Join parts with `/`; an absolute part resets the accumulator; `""` for an empty list. |
| `join2(a: string, b: string): string` | Join two parts. |
| `dirname(path: string): string` | Parent path, or `""`/`/` at the edges. |
| `basename(path: string): string` | Final component. |
| `extension(path: string): string` | Extension including the leading dot, or `""`. |
| `stem(path: string): string` | Basename without its extension. |
| `isAbsolute(path: string): bool` | True for a leading separator or a drive prefix like `C:`. |
| `components(path: string): ArrayList<string>` | Normalized path segments. |
| `withExtension(path: string, ext: string): string` | Replace or add the extension; a dot is added if missing. |

## Example

```titrate
io::println(normalize("a/b/../c"));      // a/c
io::println(normalize("C:\\temp\\..\\x")); // C:/x
io::println(join2("a/b", "../c"));       // a/c
io::println(dirname("a/b/c"));           // a/b
io::println(basename("a/b/c"));          // c
io::println(extension("a/b.txt"));       // .txt
io::println(stem("a/b.txt"));            // b
io::println(withExtension("a/b.txt", "md"));  // a/b.md
```

## Notes

- Purely lexical: symlinks and filesystem state are not resolved.
- `extension` includes the dot; the separate `tt.sys.PathUtils` module returns it without the dot and exposes `hasExtension` and `joinAll` instead.
- Empty input normalizes to `.`.
