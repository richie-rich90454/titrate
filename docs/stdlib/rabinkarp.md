# RabinKarp

Rabin-Karp rolling-hash substring search.

```titrate
import tt::algo::RabinKarp;
import tt::util::ArrayList;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `rabinKarpSearch` | `rabinKarpSearch(text: string, pattern: string): ArrayList<int>` | All start indices where `pattern` occurs |

## Example

```titrate
let hits: ArrayList<int> = rabinKarpSearch("abababa", "aba"); // [0, 2, 4]
let none: ArrayList<int> = rabinKarpSearch("abcdef", "gh");   // []
```

## Notes

- Returns overlapping matches.
- Hash collisions are verified character by character, so results are exact.
- An empty pattern, or a pattern longer than the text, returns an empty list.
- Expected O(n + m) time; uses base 256 and modulus 257.
