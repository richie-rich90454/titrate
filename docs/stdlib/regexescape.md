# RegexEscape

Turns literal text into regex-safe text by escaping metacharacters.

```titrate
import tt.regex.RegexEscape;
```

## API

| Signature | Description |
|---|---|
| `isRegexMeta(c: string): bool` | Whether a single character must be escaped to match literally. |
| `escapeRegex(s: string): string` | Escape every metacharacter in `s`; `O(n)` single pass. |
| `escapeRegexAll(parts: ArrayList<string>): ArrayList<string>` | Escape each string in a list; `O(n)` over the elements. |

## Example

```titrate
let plain: string = escapeRegex("abc");       // "abc"
let dotted: string = escapeRegex("a.b*c");    // "a\\.b\\*c"
let classy: string = escapeRegex("[x](y)|z"); // "\\[x\\]\\(y\\)\\|z"
let slash: string = escapeRegex("\\d");       // "\\\\d"

let parts: ArrayList<string> = new ArrayList<string>();
parts.add("a.b");
parts.add("c+d");
let escaped: ArrayList<string> = escapeRegexAll(parts); // ["a\\.b", "c\\+d"]

let meta: bool = isRegexMeta("."); // true
```

## Notes

- Escaped characters are `\ . ^ $ * + ? { } [ ] | ( )`.
- Characters are processed one at a time through `String.charAt`, so the input is treated as a sequence of single-character strings.
- `escapeRegexAll` returns a new list and leaves `parts` unchanged.
