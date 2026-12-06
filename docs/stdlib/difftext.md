# difftext

The `tt.lang.DiffText` module provides simple positional line-diff counting between two texts.

```titrate
import tt::lang::DiffText;
```

## API

| Signature | Description |
|---|---|
| `countLineDiffs(a: string, b: string): int` | Number of positions whose lines differ, including lines present in only one text. |
| `countSameLines(a: string, b: string): int` | Number of positions whose lines are equal. |

## Example

```titrate
io::println(Integer.toString(countLineDiffs("a\nb\nc", "a\nx\nc")));  // 1
io::println(Integer.toString(countLineDiffs("a\nb", "a\nb\nc")));    // 1
io::println(Integer.toString(countSameLines("a\nb\nc", "a\nx\nc"))); // 2
```

## Notes

- The comparison is positional, not a longest-common-subsequence diff: inserted or removed lines shift everything after them.
- An empty string splits into one empty line, so `countSameLines("", "")` is 1 while `countLineDiffs("", "")` is 0.
