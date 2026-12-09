# Levenshtein

Levenshtein edit distance between two strings.

```titrate
import tt::algo::Levenshtein;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `levenshtein` | `levenshtein(a: string, b: string): int` | Minimum edits turning `a` into `b` |

## Example

```titrate
io::println(Integer.toString(levenshtein("kitten", "sitting"))); // 3
io::println(Integer.toString(levenshtein("same", "same")));       // 0
io::println(Integer.toString(levenshtein("", "abc")));            // 3
```

## Notes

- Edits are single-character insertions, deletions, and substitutions, each costing 1.
- O(n * m) time and O(m) space.
- The distance against an empty string is the other string's length.
