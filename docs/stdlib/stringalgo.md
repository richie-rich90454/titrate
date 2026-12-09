# StringAlgo

Substring-search and string-analysis algorithms over `string` and `ArrayList<int>`.

```titrate
import tt::algo::StringAlgo;
import tt::util::ArrayList;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `kmpSearch` | `kmpSearch(text: string, pattern: string): ArrayList<int>` | KMP match start indices |
| `kmp` | `kmp(text: string, pattern: string): ArrayList<int>` | Alias of `kmpSearch` |
| `rabinKarp` | `rabinKarp(text: string, pattern: string): ArrayList<int>` | Rolling-hash search |
| `boyerMoore` | `boyerMoore(text: string, pattern: string): ArrayList<int>` | Bad-character heuristic search |
| `suffixArray` | `suffixArray(text: string): ArrayList<int>` | Suffix start indices in sorted order |
| `lcpArray` | `lcpArray(text: string, sa: ArrayList<int>): ArrayList<int>` | Kasai LCP array for a suffix array |
| `zAlgorithm` | `zAlgorithm(text: string): ArrayList<int>` | Z-array |
| `ahoCorasick` | `ahoCorasick(text: string, patterns: ArrayList<string>): HashMap<string, ArrayList<int>>` | All pattern occurrences |

## Example

```titrate
let hits: ArrayList<int> = kmpSearch("abababa", "aba"); // [0, 2, 4]
let sa: ArrayList<int> = suffixArray("banana");
let lcp: ArrayList<int> = lcpArray("banana", sa);
let z: ArrayList<int> = zAlgorithm("aabcaab");

let patterns: ArrayList<string> = new ArrayList<string>();
patterns.add("he"); patterns.add("she");
let found: HashMap<string, ArrayList<int>> = ahoCorasick("ushers", patterns);
// {"he": [2], "she": [1]}
```

## Notes

- All searches return overlapping matches and an empty list for an empty pattern or a pattern longer than the text.
- `suffixArray` uses a comparison sort and is O(n^2 log n).
- `lcpArray` expects the suffix array produced by `suffixArray`.
- `ahoCorasick` returns one entry per pattern (possibly empty) and handles duplicate patterns by index.
