# QuickSortExt

In-place quicksort with median-of-three pivot selection.

```titrate
import tt::algorithms::QuickSortExt;
```

## API

| Function | Signature | Description |
|----------|-----------|-------------|
| `quickSortInts` | `quickSortInts(arr: ArrayList<int>): void` | Sort integers ascending in-place |
| `quickSortStrings` | `quickSortStrings(arr: ArrayList<string>): void` | Sort strings lexicographically in-place |

## Example

```titrate
let nums: ArrayList<int> = new ArrayList<int>();
nums.add(5); nums.add(1); nums.add(3);
quickSortInts(nums); // [1, 3, 5]

let words: ArrayList<string> = new ArrayList<string>();
words.add("pear"); words.add("apple");
quickSortStrings(words); // ["apple", "pear"]
```

## Notes

- Sorts in place; nothing is returned.
- Not stable: equal elements may change relative order.
- Average O(n log n), worst O(n^2); recursion depth O(log n) on average.
