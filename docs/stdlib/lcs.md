# Lcs

Longest common subsequence: length and one optimal subsequence.

```titrate
import tt::algo::Lcs;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `lcsLength` | `lcsLength(a: string, b: string): int` | Length of the longest common subsequence |
| `lcs` | `lcs(a: string, b: string): string` | One longest common subsequence |

## Example

```titrate
io::println(Integer.toString(lcsLength("ABCBDAB", "BDCABA"))); // 4
io::println(lcs("abc", "abc"));                                 // "abc"
io::println(Integer.toString(lcsLength("abc", "xyz")));        // 0
```

## Notes

- O(n * m) time and space.
- `lcs` returns one optimal subsequence; ties resolve toward the upper DP cell, so the result is deterministic but not unique in general.
- Empty inputs yield length `0` and an empty string.
