# GlobToRegex

Converts shell-style glob patterns into equivalent regular expressions.

```titrate
import tt.regex.GlobToRegex;
```

## API

| Signature | Description |
|---|---|
| `globToRegexBody(glob: string): string` | Convert the glob body without anchors; `O(n)` single pass. |
| `globToRegex(glob: string): string` | Convert a glob into a full-match regex anchored with `^` and `$`. |

## Example

```titrate
let all: string = globToRegex("*");        // "^.*$"
let one: string = globToRegex("?");        // "^.$"
let mixed: string = globToRegex("a*b?c");  // "^a.*b.c$"
let cls: string = globToRegex("[abc]");    // "^[abc]$"
let neg: string = globToRegex("[!abc]");   // "^[^abc]$"
let dot: string = globToRegex("a.b");      // "^a\\.b$"

// Unanchored body, for embedding in a larger pattern
let body: string = globToRegexBody("*.txt"); // ".*\\.txt"
```

## Notes

- `*` becomes `.*` and `?` becomes `.`, so both match across path separators.
- `[!...]` becomes a negated class `[^...]`; a leading `]` in a class is treated as a literal member.
- An unterminated `[` is escaped as a literal `\\[`.
- Other regex metacharacters are escaped via `RegexEscape.isRegexMeta`.
- Character-class bodies are copied through (with `\` and `]` escaped), so ranges such as `[a-z]` keep their regex meaning.
