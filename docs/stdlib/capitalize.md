# Capitalize

Word, title, and sentence casing helpers over `string`. Each function is O(n) and returns a new string; empty input returns an empty string.

```titrate
import tt::text::Capitalize;
```

## API

| Function | Signature | Description |
|---|---|---|
| `capitalize` | `capitalize(word: string): string` | Uppercase the first character, lowercase the rest. |
| `titleCase` | `titleCase(text: string): string` | Capitalize the first letter of each whitespace-delimited word. |
| `sentenceCase` | `sentenceCase(text: string): string` | Uppercase the first character, lowercase the remainder. |

## Example

```titrate
io::println(capitalize("hELLO"));        // Hello
io::println(titleCase("hello WORLD"));   // Hello World
io::println(sentenceCase("hELLO wORLD")); // Hello world
io::println(titleCase(""));              // (empty)
```

## Notes

- `titleCase` treats only whitespace as a word boundary, so `"a-b"` becomes `"A-b"`.
- `capitalize` and `sentenceCase` behave identically; both exist for readability.
- Input is not trimmed.
