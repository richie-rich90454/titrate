# RegexSplit

Splits text on a literal pattern, optionally keeping the delimiters. Despite the module name, the pattern is matched literally, not as a regular expression.

```titrate
import tt.regex.RegexSplit;
```

## API

| Signature | Description |
|---|---|
| `splitLiteralKeep(text: string, pattern: string, keepDelimiters: bool): ArrayList<string>` | Split on every occurrence; when `keepDelimiters` is true each delimiter is emitted as its own part. |
| `splitLiteral(text: string, pattern: string): ArrayList<string>` | Split on a literal pattern, discarding delimiters. |

## Example

```titrate
let parts: ArrayList<string> = splitLiteral("a,b,c", ",");
// ["a", "b", "c"]

let kept: ArrayList<string> = splitLiteralKeep("a,b", ",", true);
// ["a", ",", "b"]

let whole: ArrayList<string> = splitLiteral("abc", ""); // ["abc"]
let empty: ArrayList<string> = splitLiteral("", ",");   // [""]
```

## Notes

- An empty pattern returns the text unchanged as a single part.
- Matches are non-overlapping and left to right.
- A trailing delimiter produces a trailing empty part, for example `"a,"` splits into `["a", ""]`.
- Cost is `O(n)` over the text. The input text is not modified.
