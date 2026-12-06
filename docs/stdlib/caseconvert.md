# CaseConvert

Splits identifiers and prose into words, then rejoins them using common naming conventions: snake_case, kebab-case, camelCase, and friends. Word splitting handles non-alphanumeric separators, camelCase boundaries, and acronym boundaries (e.g. `XMLHttpRequest`).

```titrate
import tt::text::CaseConvert;
import tt::util::ArrayList;
```

## API

| Function | Signature | Description |
|---|---|---|
| `words` | `words(s: string): ArrayList<string>` | Split into lowercase words. |
| `toSnakeCase` | `toSnakeCase(s: string): string` | Join with `_`. |
| `toKebabCase` | `toKebabCase(s: string): string` | Join with `-`. |
| `toDotCase` | `toDotCase(s: string): string` | Join with `.`. |
| `toConstantCase` | `toConstantCase(s: string): string` | Uppercase snake case. |
| `toCamelCase` | `toCamelCase(s: string): string` | camelCase. |
| `toPascalCase` | `toPascalCase(s: string): string` | PascalCase. |
| `acronym` | `acronym(s: string): string` | First letter of every word, uppercased. |
| `collapseWhitespace` | `collapseWhitespace(s: string): string` | Collapse whitespace runs and trim. |

## Example

```titrate
io::println(toSnakeCase("XMLHttpRequest")); // xml_http_request
io::println(toKebabCase("hello world"));    // hello-world
io::println(toCamelCase("hello_world"));    // helloWorld
io::println(toPascalCase("hello-world"));   // HelloWorld
io::println(acronym("xml http request"));   // XHR
io::println(collapseWhitespace("  a   b \n c  ")); // a b c
```

## Notes

- `words` lowercases every word, so original casing is not preserved.
- `toCamelCase`/`toPascalCase` on empty input return an empty string.
- `collapseWhitespace` trims leading and trailing whitespace.
