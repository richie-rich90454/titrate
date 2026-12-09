# KmpSearch

Knuth-Morris-Pratt substring search.

```titrate
import tt::algo::KmpSearch;
import tt::util::ArrayList;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `kmpSearchAll` | `kmpSearchAll(text: string, pattern: string): ArrayList<int>` | All start indices where `pattern` occurs |

## Example

```titrate
let hits: ArrayList<int> = kmpSearchAll("abababa", "aba"); // [0, 2, 4]
let blocks: ArrayList<int> = kmpSearchAll("aaaa", "a");    // [0, 1, 2, 3]
let none: ArrayList<int> = kmpSearchAll("abc", "abcd");    // []
```

## Notes

- Returns overlapping matches.
- An empty pattern, or a pattern longer than the text, returns an empty list.
- O(n + m) time and O(m) space (the LPS table).
